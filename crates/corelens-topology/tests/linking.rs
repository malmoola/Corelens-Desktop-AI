//! Linking that the field gets wrong: a port spelled the far OS's way,
//! several neighbours on one port, a neighbour that is the device itself,
//! one named by a MAC or with a null management address, CDP heard
//! through a switch that does not speak it, virtual-router MACs, and layer
//! 3 on shared, reused and tunnel subnets. Invented names and
//! documentation addresses only.

use std::collections::BTreeMap;

use corelens_topology::*;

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

fn device(id: &str, os: &str, tables: Vec<(&str, Vec<Row>)>) -> DeviceIn {
    let mut t: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (name, rows) in tables {
        t.entry(name.to_string()).or_default().extend(rows);
    }
    let n: u8 = id.bytes().map(|b| b % 50).sum::<u8>() % 200 + 1;
    DeviceIn {
        device_id: id.into(),
        host: format!("192.0.2.{n}"),
        os: Some(os.into()),
        role: Some("switch".into()),
        prompt: format!("{}#", id.to_uppercase()),
        version_text: String::new(),
        tables: t,
    }
}

fn named(id: &str, serial: &str) -> (&'static str, Vec<Row>) {
    (
        "device",
        vec![row(
            "show_version",
            &[("hostname", &id.to_uppercase()), ("serial", serial)],
        )],
    )
}

fn ifaces(names: &[&str]) -> (&'static str, Vec<Row>) {
    (
        "interface",
        names
            .iter()
            .map(|n| row("show_interfaces", &[("name", n)]))
            .collect(),
    )
}

fn lldp(local: &str, name: &str, port: &str) -> Row {
    row(
        "show_lldp_neighbors_detail",
        &[
            ("local_if", local),
            ("rem_sysname", name),
            ("rem_port_id", port),
            ("proto", "lldp"),
        ],
    )
}

fn cdp(local: &str, name: &str, port: &str) -> Row {
    row(
        "show_cdp_neighbors_detail",
        &[
            ("local_if", local),
            ("rem_sysname", name),
            ("rem_port_id", port),
            ("rem_platform", "cisco WS-C2960X-24TS-L"),
            ("proto", "cdp"),
        ],
    )
}

fn node<'a>(g: &'a Graph, name: &str) -> &'a Node {
    g.nodes.iter().find(|n| n.name == name).unwrap_or_else(|| {
        panic!(
            "no node {name}: {:?}",
            g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
        )
    })
}

fn links_between<'a>(g: &'a Graph, a: &str, b: &str) -> Vec<&'a Link> {
    let (a, b) = (node(g, a).id.clone(), node(g, b).id.clone());
    g.links
        .iter()
        .filter(|l| (l.a.node == a && l.b.node == b) || (l.a.node == b && l.b.node == a))
        .collect()
}

fn port_of(g: &Graph, l: &Link, name: &str) -> Option<String> {
    let id = &node(g, name).id;
    if &l.a.node == id {
        l.a.port.clone()
    } else {
        l.b.port.clone()
    }
}

fn finding<'a>(g: &'a Graph, kind: &str) -> Vec<&'a Finding> {
    g.findings.iter().filter(|f| f.kind == kind).collect()
}

// ---------------------------------------------------------------- names

/// A Comware switch's LLDP table writes its own port `XGE1/0/49` and its
/// interface table `Ten-GigabitEthernet1/0/49`; the Catalyst across the
/// cable is told the short form. One cable, the port in the switch's own
/// long form, seen from both ends. Huawei's `XGE` is XGigabitEthernet.
#[test]
fn a_port_spelled_another_way_is_found_by_the_far_os_s_rules() {
    for (os, long) in [
        ("hpe_comware", "Ten-GigabitEthernet1/0/49"),
        ("huawei_vrp", "XGigabitEthernet1/0/49"),
    ] {
        let h = device(
            "h1",
            os,
            vec![
                named("h1", "FAKEH0000001"),
                ifaces(&[long]),
                ("neighbor", vec![lldp("XGE1/0/49", "C1", "Te1/1/1")]),
            ],
        );
        let c = device(
            "c1",
            "cisco_ios",
            vec![
                named("c1", "FAKEC0000001"),
                ifaces(&["TenGigabitEthernet1/1/1"]),
                ("neighbor", vec![lldp("Te1/1/1", "H1", "XGE1/0/49")]),
            ],
        );
        let g = build(&[h, c]);
        let ls = links_between(&g, "H1", "C1");
        assert_eq!(ls.len(), 1, "{os}: one cable: {ls:#?}");
        assert_eq!(port_of(&g, ls[0], "H1").as_deref(), Some(long), "{os}");
        assert_eq!(
            port_of(&g, ls[0], "C1").as_deref(),
            Some("TenGigabitEthernet1/1/1"),
            "{os}"
        );
        assert!(ls[0].both_directions, "{os}: {:#?}", ls[0]);
    }
}

/// netutils' trap: on a Cisco, `PO1/0` is a POS interface and `Po1` a
/// Port-channel. A neighbour naming `PO1/0` is cabled to the POS port.
#[test]
fn a_pos_port_is_not_a_port_channel() {
    let r = device(
        "r1",
        "cisco_ios",
        vec![
            named("r1", "FAKER0000001"),
            ifaces(&["POS1/0", "Port-channel1"]),
        ],
    );
    let s = device(
        "s1",
        "cisco_ios",
        vec![
            named("s1", "FAKES0000001"),
            ifaces(&["GigabitEthernet0/1"]),
            ("neighbor", vec![cdp("Gi0/1", "R1", "PO1/0")]),
        ],
    );
    let g = build(&[r, s]);
    let ls = links_between(&g, "R1", "S1");
    assert_eq!(port_of(&g, ls[0], "R1").as_deref(), Some("POS1/0"));
}

// ---------------------------------------------------------- false links

/// Three switches behind an unmanaged switch that floods LLDP: each hears
/// the other two on one port. One shared segment joined to the three
/// ports, no cable between any two of them, and the flooding reported.
#[test]
fn several_neighbours_on_one_port_are_a_shared_segment() {
    let d1 = device(
        "d1",
        "cisco_ios",
        vec![
            named("d1", "FAKED0000001"),
            ifaces(&["GigabitEthernet1/0/10"]),
            (
                "neighbor",
                vec![
                    lldp("Gi1/0/10", "A3", "Gi1/0/48"),
                    lldp("Gi1/0/10", "A4", "Gi1/0/48"),
                ],
            ),
        ],
    );
    let a3 = device(
        "a3",
        "cisco_ios",
        vec![
            named("a3", "FAKEA0000003"),
            ifaces(&["GigabitEthernet1/0/48"]),
            (
                "neighbor",
                vec![
                    lldp("Gi1/0/48", "D1", "Gi1/0/10"),
                    lldp("Gi1/0/48", "A4", "Gi1/0/48"),
                ],
            ),
        ],
    );
    let a4 = device(
        "a4",
        "cisco_ios",
        vec![
            named("a4", "FAKEA0000004"),
            ifaces(&["GigabitEthernet1/0/48"]),
            (
                "neighbor",
                vec![
                    lldp("Gi1/0/48", "D1", "Gi1/0/10"),
                    lldp("Gi1/0/48", "A3", "Gi1/0/48"),
                ],
            ),
        ],
    );
    let g = build(&[d1, a3, a4]);
    for (a, b) in [("D1", "A3"), ("D1", "A4"), ("A3", "A4")] {
        assert!(
            links_between(&g, a, b).is_empty(),
            "{a}–{b} is no cable: {:#?}",
            g.links
        );
    }
    let seg: Vec<&Node> = g
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::UnknownSwitch)
        .collect();
    assert_eq!(seg.len(), 1, "{:#?}", g.nodes);
    let mut ends: Vec<(String, String)> = g
        .links
        .iter()
        .filter(|l| l.b.node == seg[0].id || l.a.node == seg[0].id)
        .map(|l| {
            let e = if l.a.node == seg[0].id { &l.b } else { &l.a };
            (
                g.node(&e.node).unwrap().name.clone(),
                e.port.clone().unwrap_or_default(),
            )
        })
        .collect();
    ends.sort();
    assert_eq!(
        ends,
        vec![
            ("A3".into(), "GigabitEthernet1/0/48".into()),
            ("A4".into(), "GigabitEthernet1/0/48".into()),
            ("D1".into(), "GigabitEthernet1/0/10".into())
        ]
    );
    assert_eq!(
        finding(&g, "lldp_flooding_suspected").len(),
        1,
        "{:#?}",
        g.findings
    );
}

/// One box that CDP finds and LLDP's chassis ID cannot (a placeholder of
/// the same name) is one box heard twice, not two behind a hub.
#[test]
fn one_box_heard_under_one_name_twice_is_no_shared_segment() {
    let s1 = device(
        "s1",
        "cisco_ios",
        vec![
            named("s1", "FAKES0000001"),
            ifaces(&["GigabitEthernet1/0/1"]),
            (
                "neighbor",
                vec![
                    cdp("Gi1/0/1", "S2", "Gi1/0/2"),
                    row(
                        "show_lldp_neighbors_detail",
                        &[
                            ("local_if", "Gi1/0/1"),
                            ("rem_sysname", "S2"),
                            ("rem_chassis_id", "0000.5e00.53ee"),
                            ("rem_port_id", "Gi1/0/2"),
                            ("proto", "lldp"),
                        ],
                    ),
                ],
            ),
        ],
    );
    let s2 = device(
        "s2",
        "cisco_ios",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[
                        ("hostname", "S2"),
                        ("serial", "FAKES0000002"),
                        ("base_mac", "0000.5e00.5302"),
                    ],
                )],
            ),
            ifaces(&["GigabitEthernet1/0/2"]),
        ],
    );
    let g = build(&[s1, s2]);
    assert!(
        !g.nodes.iter().any(|n| n.kind == NodeKind::UnknownSwitch),
        "{:#?}",
        g.nodes
    );
    assert!(
        finding(&g, "lldp_flooding_suspected").is_empty()
            && finding(&g, "cdp_through_switch").is_empty(),
        "{:#?}",
        g.findings
    );
}

/// D1 and A3 are cabled to a switch nobody collected that speaks LLDP and
/// floods CDP. Each hears that switch over LLDP and the other over CDP on
/// the same port: the cables are to the switch, CDP's claim is not one.
#[test]
fn cdp_heard_through_a_switch_that_speaks_only_lldp_is_not_a_cable() {
    let sw = |local: &str, port: &str| {
        row(
            "show_lldp_neighbors_detail",
            &[
                ("local_if", local),
                ("rem_sysname", "LLDP-ONLY"),
                ("rem_chassis_id", "0000.5e00.53aa"),
                ("rem_port_id", port),
                ("proto", "lldp"),
            ],
        )
    };
    let d1 = device(
        "d1",
        "cisco_ios",
        vec![
            named("d1", "FAKED0000001"),
            ifaces(&["GigabitEthernet1/0/1"]),
            (
                "neighbor",
                vec![sw("Gi1/0/1", "1"), cdp("Gi1/0/1", "A3", "Gi1/0/48")],
            ),
        ],
    );
    let a3 = device(
        "a3",
        "cisco_ios",
        vec![
            named("a3", "FAKEA0000003"),
            ifaces(&["GigabitEthernet1/0/48"]),
            (
                "neighbor",
                vec![sw("Gi1/0/48", "2"), cdp("Gi1/0/48", "D1", "Gi1/0/1")],
            ),
        ],
    );
    let g = build(&[d1, a3]);
    assert!(links_between(&g, "D1", "A3").is_empty(), "{:#?}", g.links);
    assert_eq!(links_between(&g, "D1", "LLDP-ONLY").len(), 1);
    assert_eq!(links_between(&g, "A3", "LLDP-ONLY").len(), 1);
    assert_eq!(
        finding(&g, "cdp_through_switch").len(),
        2,
        "{:#?}",
        g.findings
    );
}

/// CDP and LLDP disagree about the far port of one cable: LLDP's is taken
/// and the disagreement is reported.
#[test]
fn sources_that_disagree_about_a_port_are_reported_and_lldp_wins() {
    let s1 = device(
        "s1",
        "cisco_ios",
        vec![
            named("s1", "FAKES0000001"),
            ifaces(&["GigabitEthernet1/0/1"]),
            (
                "neighbor",
                vec![
                    cdp("Gi1/0/1", "S2", "Gi1/0/2"),
                    lldp("Gi1/0/1", "S2", "Gi1/0/3"),
                ],
            ),
        ],
    );
    let s2 = device(
        "s2",
        "cisco_ios",
        vec![
            named("s2", "FAKES0000002"),
            ifaces(&["GigabitEthernet1/0/2", "GigabitEthernet1/0/3"]),
        ],
    );
    let g = build(&[s1, s2]);
    let ls = links_between(&g, "S1", "S2");
    assert_eq!(ls.len(), 1, "{ls:#?}");
    assert_eq!(
        port_of(&g, ls[0], "S2").as_deref(),
        Some("GigabitEthernet1/0/3")
    );
    assert_eq!(
        finding(&g, "sources_disagree").len(),
        1,
        "{:#?}",
        g.findings
    );
}

/// Two neighbours nobody collected that advertise 0.0.0.0 and the
/// loopback as their management address are two boxes, known by name and
/// chassis, and neither address is theirs.
#[test]
fn a_null_management_address_names_nobody() {
    let n = |local: &str, name: &str, chassis: &str, ip: &str| {
        row(
            "show_lldp_neighbors_detail",
            &[
                ("local_if", local),
                ("rem_sysname", name),
                ("rem_chassis_id", chassis),
                ("rem_port_id", "eth0"),
                ("rem_mgmt_ip", ip),
                ("proto", "lldp"),
            ],
        )
    };
    let s1 = device(
        "s1",
        "cisco_ios",
        vec![
            named("s1", "FAKES0000001"),
            (
                "neighbor",
                vec![
                    n("Gi1/0/5", "CAM-1", "0000.5e00.5301", "0.0.0.0"),
                    n("Gi1/0/6", "CAM-2", "0000.5e00.5302", "0.0.0.0"),
                    n("Gi1/0/7", "CAM-3", "0000.5e00.5303", "127.0.0.1"),
                ],
            ),
        ],
    );
    let g = build(&[s1]);
    for c in ["CAM-1", "CAM-2", "CAM-3"] {
        let cam = node(&g, c);
        assert_eq!(links_between(&g, "S1", c).len(), 1, "{c}");
        assert!(
            cam.mgmt_ip.is_none() && cam.addresses.is_empty(),
            "{c}: {cam:#?}"
        );
    }
}

/// A neighbour whose name is a MAC (lldpd with no host name) is the box
/// that has that MAC; one nobody has is no node, and is reported.
#[test]
fn a_neighbour_named_by_a_mac_is_found_by_it_or_dropped() {
    let s1 = device(
        "s1",
        "cisco_ios",
        vec![
            named("s1", "FAKES0000001"),
            (
                "neighbor",
                vec![
                    lldp("Gi1/0/1", "00:00:5e:00:53:21", "Gi1/0/2"),
                    lldp("Gi1/0/9", "00:00:5e:00:53:99", "eth0"),
                ],
            ),
        ],
    );
    let s2 = device(
        "s2",
        "cisco_ios",
        vec![
            named("s2", "FAKES0000002"),
            (
                "interface",
                vec![row(
                    "show_interfaces",
                    &[("name", "GigabitEthernet1/0/2"), ("mac", "0000.5e00.5321")],
                )],
            ),
        ],
    );
    let g = build(&[s1, s2]);
    assert_eq!(links_between(&g, "S1", "S2").len(), 1, "{:#?}", g.links);
    assert!(
        !g.nodes.iter().any(|n| n.name.contains(':')),
        "no node named by a MAC: {:?}",
        g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
    assert_eq!(
        finding(&g, "neighbor_named_by_mac").len(),
        1,
        "{:#?}",
        g.findings
    );
}

/// A switch that hears itself, by its name or by a stack member's MAC,
/// has a loop between two of its own ports: reported, never a link or a
/// placeholder.
#[test]
fn a_device_that_hears_itself_is_reported_not_linked() {
    let member = |m: &str, serial: &str, mac: &str| {
        row(
            "show_switch",
            &[("member", m), ("serial", serial), ("mac", mac)],
        )
    };
    let s1 = device(
        "s1",
        "cisco_ios",
        vec![
            named("s1", "FAKES0000001"),
            (
                "ha_pair",
                vec![
                    member("1", "FAKES0000001", "0000.5e00.5311"),
                    member("2", "FAKES0000011", "0000.5e00.5312"),
                ],
            ),
            (
                "neighbor",
                vec![
                    lldp("Gi1/0/1", "S1", "Gi1/0/2"),
                    row(
                        "show_lldp_neighbors_detail",
                        &[
                            ("local_if", "Gi1/0/3"),
                            ("rem_sysname", "s1-member2"),
                            ("rem_chassis_id", "0000.5e00.5312"),
                            ("rem_port_id", "Gi2/0/3"),
                            ("proto", "lldp"),
                        ],
                    ),
                ],
            ),
        ],
    );
    let g = build(&[s1]);
    assert!(g.links.is_empty(), "{:#?}", g.links);
    assert_eq!(
        g.nodes.len(),
        1,
        "{:?}",
        g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
    assert_eq!(
        finding(&g, "neighbor_is_self").len(),
        2,
        "{:#?}",
        g.findings
    );
}

/// A cable one end reports where the other end runs the same protocol and
/// says nothing of it: unidirectional, reported. A neighbour that was not
/// collected is listed as such.
#[test]
fn one_sided_cables_and_uncollected_neighbours_are_reported() {
    let s1 = device(
        "s1",
        "cisco_ios",
        vec![
            named("s1", "FAKES0000001"),
            (
                "neighbor",
                vec![
                    lldp("Gi1/0/1", "S2", "Gi1/0/2"),
                    lldp("Gi1/0/9", "AP-1", "eth0"),
                ],
            ),
        ],
    );
    let s2 = device(
        "s2",
        "cisco_ios",
        vec![
            named("s2", "FAKES0000002"),
            ifaces(&["GigabitEthernet1/0/2"]),
            ("neighbor", vec![lldp("Gi1/0/7", "AP-2", "eth0")]),
        ],
    );
    let g = build(&[s1, s2]);
    let u = finding(&g, "unidirectional_link");
    assert_eq!(u.len(), 1, "{:#?}", g.findings);
    assert!(
        u[0].note.contains("S1") && u[0].note.contains("S2"),
        "{}",
        u[0].note
    );
    let n = finding(&g, "neighbors_not_collected");
    assert_eq!(n.len(), 1, "{:#?}", g.findings);
    assert!(
        n[0].note.contains("AP-1") && n[0].note.contains("AP-2"),
        "{}",
        n[0].note
    );
}

/// One address on two boxes' physical ports, one MAC on two boxes'
/// physical ports: duplicates, reported.
#[test]
fn duplicate_addresses_and_macs_are_reported() {
    let box_ = |id: &str, serial: &str| {
        device(
            id,
            "cisco_ios",
            vec![
                named(id, serial),
                (
                    "interface",
                    vec![row(
                        "show_interfaces",
                        &[("name", "GigabitEthernet0/1"), ("mac", "0000.5e00.5340")],
                    )],
                ),
                (
                    "ip_address",
                    vec![row(
                        "show_ip_interface_brief",
                        &[
                            ("interface", "GigabitEthernet0/1"),
                            ("ip", "198.51.100.40"),
                            ("prefixlen", "24"),
                        ],
                    )],
                ),
            ],
        )
    };
    let g = build(&[box_("r1", "FAKER0000001"), box_("r2", "FAKER0000002")]);
    assert_eq!(
        finding(&g, "duplicate_address").len(),
        1,
        "{:#?}",
        g.findings
    );
    assert_eq!(finding(&g, "duplicate_mac").len(), 1, "{:#?}", g.findings);
}

/// HSRP's, VRRP's and GLBP's virtual MACs are a role, not a box: never
/// an endpoint, never placed.
#[test]
fn a_virtual_router_mac_is_no_endpoint() {
    let mt = |mac: &str, port: &str| {
        row(
            "show_mac_address_table",
            &[
                ("vlan", "10"),
                ("mac", mac),
                ("interface", port),
                ("type", "DYNAMIC"),
            ],
        )
    };
    let s1 = device(
        "s1",
        "cisco_ios",
        vec![
            named("s1", "FAKES0000001"),
            (
                "mac_table",
                vec![
                    mt("0000.0c07.ac0a", "Gi1/0/1"),
                    mt("0000.0c9f.f00a", "Gi1/0/2"),
                    mt("0000.5e00.010a", "Gi1/0/3"),
                    mt("0007.b400.0a01", "Gi1/0/4"),
                    mt("0000.5e00.5355", "Gi1/0/5"),
                ],
            ),
            (
                "arp",
                vec![row(
                    "show_ip_arp",
                    &[
                        ("ip", "198.51.100.1"),
                        ("mac", "0000.0c07.ac0a"),
                        ("interface", "Vlan10"),
                    ],
                )],
            ),
        ],
    );
    let g = build(&[s1]);
    let macs: Vec<&str> = g.endpoints.iter().map(|e| e.mac.as_str()).collect();
    assert_eq!(
        macs,
        vec!["00005e005355"],
        "only the host is an endpoint: {:#?}",
        g.endpoints
    );
}

// ------------------------------------------------------------- layer 3

fn router(id: &str, addrs: &[(&str, &str, &str, &str)]) -> DeviceIn {
    device(
        id,
        "cisco_ios",
        vec![
            named(id, &format!("FAKE{}0000", id.to_uppercase())),
            (
                "ip_address",
                addrs
                    .iter()
                    .map(|(i, ip, len, vrf)| {
                        row(
                            "show_ip_interface_brief",
                            &[
                                ("interface", i),
                                ("ip", ip),
                                ("prefixlen", len),
                                ("vrf", vrf),
                            ],
                        )
                    })
                    .collect(),
            ),
        ],
    )
}

/// Five routers on one /24 are one segment with five members, not ten
/// adjacencies; two on a /30 are one adjacency.
#[test]
fn a_subnet_with_many_routers_is_a_segment_not_a_mesh() {
    let mut rs: Vec<DeviceIn> = (1..=5)
        .map(|i| {
            router(
                &format!("r{i}"),
                &[("GigabitEthernet0/0", &format!("192.0.2.{i}"), "24", "")],
            )
        })
        .collect();
    rs[0].tables.get_mut("ip_address").unwrap().push(row(
        "show_ip_interface_brief",
        &[
            ("interface", "GigabitEthernet0/1"),
            ("ip", "198.51.100.1"),
            ("prefixlen", "30"),
        ],
    ));
    rs[1].tables.get_mut("ip_address").unwrap().push(row(
        "show_ip_interface_brief",
        &[
            ("interface", "GigabitEthernet0/1"),
            ("ip", "198.51.100.2"),
            ("prefixlen", "30"),
        ],
    ));
    let g = build(&rs);
    assert!(
        g.l3.iter().all(|a| a.subnet != "192.0.2.0/24"),
        "{:#?}",
        g.l3
    );
    let seg: Vec<&L3Segment> = g
        .l3_segments
        .iter()
        .filter(|s| s.subnet == "192.0.2.0/24")
        .collect();
    assert_eq!(seg.len(), 1, "{:#?}", g.l3_segments);
    assert_eq!(seg[0].members.len(), 5);
    assert_eq!(
        g.l3.iter()
            .filter(|a| a.subnet == "198.51.100.0/30")
            .count(),
        1
    );
}

/// An address several commands list is one address of the box, with the
/// interface and the prefix length whichever of them gave, however each
/// spells the interface; 0.0.0.0 on an interface with no address is none;
/// and the same address on another interface (an unnumbered link that
/// borrows a loopback's) stays a line of its own.
#[test]
fn an_address_several_commands_list_is_one_address_with_its_length() {
    let fw = device(
        "fw1",
        "fortios",
        vec![
            named("fw1", "FAKEFW10000"),
            (
                "ip_address",
                vec![
                    row(
                        "get_system_interface_physical",
                        &[
                            ("interface", "internal"),
                            ("ip", "198.51.100.1"),
                            ("prefixlen", "255.255.255.0"),
                        ],
                    ),
                    row(
                        "show_system_interface",
                        &[
                            ("interface", "internal"),
                            ("ip", "198.51.100.1"),
                            ("prefixlen", "255.255.255.0"),
                        ],
                    ),
                    row(
                        "get_system_interface",
                        &[
                            ("interface", "internal"),
                            ("ip", "198.51.100.1"),
                            ("prefixlen", "255.255.255.0"),
                        ],
                    ),
                    row(
                        "get_system_interface",
                        &[
                            ("interface", "internal2"),
                            ("ip", "0.0.0.0"),
                            ("prefixlen", "0.0.0.0"),
                        ],
                    ),
                    row("get_system_interface", &[("interface", "wan1")]),
                ],
            ),
        ],
    );
    let sw = device(
        "sw1",
        "cisco_ios",
        vec![
            named("sw1", "FAKESW10000"),
            (
                "ip_address",
                vec![
                    row(
                        "show_ip_interface_brief",
                        &[("interface", "Vlan1"), ("ip", "198.51.100.7")],
                    ),
                    row(
                        "show_ip_interface_brief",
                        &[("interface", "GigabitEthernet0/1"), ("ip", "unassigned")],
                    ),
                    row(
                        "show_interfaces",
                        &[
                            ("interface", "Vlan1"),
                            ("ip", "198.51.100.7"),
                            ("prefixlen", "24"),
                        ],
                    ),
                    row(
                        "show_interfaces",
                        &[
                            ("interface", "GigabitEthernet0/2"),
                            ("ip", "203.0.113.1"),
                            ("prefixlen", "30"),
                        ],
                    ),
                    row(
                        "show_ip_interface_brief",
                        &[("interface", "Gi0/2"), ("ip", "203.0.113.1")],
                    ),
                    row(
                        "show_interfaces",
                        &[
                            ("interface", "Loopback0"),
                            ("ip", "203.0.113.9"),
                            ("prefixlen", "32"),
                        ],
                    ),
                    row(
                        "show_ip_interface_brief",
                        &[("interface", "Serial0/0/0"), ("ip", "203.0.113.9")],
                    ),
                ],
            ),
        ],
    );
    for devices in [[fw.clone(), sw.clone()], [sw, fw]] {
        let g = build(&devices);
        let of = |name: &str| -> Vec<(String, Option<String>, Option<u8>)> {
            g.nodes
                .iter()
                .find(|n| n.name == name)
                .unwrap()
                .addresses
                .iter()
                .map(|(ip, iface, len, _)| (ip.clone(), iface.clone(), *len))
                .collect()
        };
        assert_eq!(
            of("FW1"),
            vec![(
                "198.51.100.1".to_string(),
                Some("internal".into()),
                Some(24)
            )]
        );
        assert_eq!(
            of("SW1"),
            vec![
                ("198.51.100.7".to_string(), Some("Vlan1".into()), Some(24)),
                (
                    "203.0.113.1".to_string(),
                    Some("GigabitEthernet0/2".into()),
                    Some(30)
                ),
                (
                    "203.0.113.9".to_string(),
                    Some("Loopback0".into()),
                    Some(32)
                ),
                ("203.0.113.9".to_string(), Some("Serial0/0/0".into()), None),
            ]
        );
        assert_eq!(g.l3.len(), 1, "{:#?}", g.l3);
        assert_eq!(g.l3[0].subnet, "198.51.100.0/24");
    }
}

/// An address two routers both own (an FHRP virtual address, anycast)
/// joins neither to the other; a tunnel's subnet is an overlay, not a LAN.
#[test]
fn shared_addresses_and_tunnels_are_no_adjacency() {
    let r1 = router(
        "r1",
        &[
            ("Vlan10", "192.0.2.254", "24", ""),
            ("Tunnel0", "10.9.0.1", "24", ""),
        ],
    );
    let r2 = router(
        "r2",
        &[
            ("Vlan10", "192.0.2.254", "24", ""),
            ("Tunnel0", "10.9.0.2", "24", ""),
        ],
    );
    let g = build(&[r1, r2]);
    assert!(
        g.l3.is_empty() && g.l3_segments.is_empty(),
        "{:#?} {:#?}",
        g.l3,
        g.l3_segments
    );
}

/// One /30 in two VRFs is two links; the same /30 on four routers in one
/// table is address space used twice, and only the pair a cable joins is
/// an adjacency.
#[test]
fn a_slash_30_used_twice_is_scoped_by_vrf_or_by_its_cable() {
    let g = build(&[
        router("r1", &[("Gi0/0", "10.0.0.1", "30", "A")]),
        router("r2", &[("Gi0/0", "10.0.0.2", "30", "A")]),
        router("r3", &[("Gi0/0", "10.0.0.1", "30", "B")]),
        router("r4", &[("Gi0/0", "10.0.0.2", "30", "B")]),
    ]);
    let pairs: Vec<(String, String)> =
        g.l3.iter()
            .map(|a| {
                (
                    g.node(&a.a).unwrap().name.clone(),
                    g.node(&a.b).unwrap().name.clone(),
                )
            })
            .collect();
    assert_eq!(pairs.len(), 2, "{pairs:?}");
    assert!(
        pairs
            .iter()
            .all(|(a, b)| (a, b) == (&"R1".to_string(), &"R2".to_string())
                || (a, b) == (&"R3".to_string(), &"R4".to_string())),
        "{pairs:?}"
    );
    // The same four in one table, R1 cabled to R2 only.
    let mut rs = vec![
        router("r1", &[("GigabitEthernet0/0", "10.0.0.1", "30", "")]),
        router("r2", &[("GigabitEthernet0/0", "10.0.0.2", "30", "")]),
        router("r3", &[("GigabitEthernet0/0", "10.0.0.1", "30", "")]),
        router("r4", &[("GigabitEthernet0/0", "10.0.0.2", "30", "")]),
    ];
    rs[0]
        .tables
        .insert("neighbor".into(), vec![cdp("Gi0/0", "R2", "Gi0/0")]);
    let g = build(&rs);
    let pairs: Vec<(String, String)> =
        g.l3.iter()
            .map(|a| {
                (
                    g.node(&a.a).unwrap().name.clone(),
                    g.node(&a.b).unwrap().name.clone(),
                )
            })
            .collect();
    assert_eq!(pairs, vec![("R1".to_string(), "R2".to_string())]);
    assert_eq!(
        finding(&g, "address_space_reused").len(),
        1,
        "{:#?}",
        g.findings
    );
}

/// A shared subnet whose far address is in the near router's ARP table is
/// confirmed by it.
#[test]
fn arp_confirms_a_shared_subnet() {
    let mut r1 = router("r1", &[("GigabitEthernet0/0", "10.0.0.1", "31", "")]);
    r1.tables.insert(
        "arp".into(),
        vec![row(
            "show_ip_arp",
            &[
                ("ip", "10.0.0.0"),
                ("mac", "0000.5e00.5377"),
                ("interface", "GigabitEthernet0/0"),
            ],
        )],
    );
    let r2 = router("r2", &[("GigabitEthernet0/0", "10.0.0.0", "31", "")]);
    let g = build(&[r1, r2]);
    assert_eq!(g.l3.len(), 1);
    assert_eq!(g.l3[0].confirmed_by, vec!["arp"]);
    assert!(g.l3[0].confidence > 0.4);
}

fn ospf(neighbor_ip: &str, neighbor_id: Option<&str>) -> Row {
    let mut cols = vec![
        ("neighbor_ip", neighbor_ip),
        ("state", "FULL/ -"),
        ("proto", "ospf"),
    ];
    if let Some(id) = neighbor_id {
        cols.push(("neighbor_id", id));
    }
    row("show_ip_ospf_neighbor", &cols)
}

fn l3_pairs(g: &Graph) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> =
        g.l3.iter()
            .map(|a| {
                let (x, y) = (
                    g.node(&a.a).unwrap().name.clone(),
                    g.node(&a.b).unwrap().name.clone(),
                );
                if x <= y {
                    (x, y)
                } else {
                    (y, x)
                }
            })
            .collect();
    v.sort();
    v
}

/// The same /30 at two sites in one table. A routing neighbour named only
/// by an address two boxes own could be either of them, so it confirms
/// nothing; a router ID only one box owns names that box.
#[test]
fn a_routing_neighbour_on_reused_addresses_names_no_one_unless_unique() {
    let mut rs = vec![
        router("r1", &[("GigabitEthernet0/0", "10.0.0.1", "30", "")]),
        router("r2", &[("GigabitEthernet0/0", "10.0.0.2", "30", "")]),
        router("r3", &[("GigabitEthernet0/0", "10.0.0.1", "30", "")]),
        router(
            "r4",
            &[
                ("GigabitEthernet0/0", "10.0.0.2", "30", ""),
                ("Loopback0", "198.51.100.4", "32", ""),
            ],
        ),
    ];
    rs[0]
        .tables
        .insert("neighbor".into(), vec![cdp("Gi0/0", "R2", "Gi0/0")]);
    rs[2].tables.insert(
        "routing_neighbor".into(),
        vec![ospf("10.0.0.2", Some("198.51.100.4"))],
    );
    rs[3]
        .tables
        .insert("routing_neighbor".into(), vec![ospf("10.0.0.1", None)]);
    let g = build(&rs);
    assert_eq!(
        l3_pairs(&g),
        vec![
            ("R1".to_string(), "R2".to_string()),
            ("R3".to_string(), "R4".to_string())
        ],
        "{:#?}",
        g.l3
    );
    let r34 =
        g.l3.iter()
            .find(|a| [&a.a, &a.b].iter().any(|n| g.node(n).unwrap().name == "R3"))
            .unwrap();
    assert_eq!(r34.confirmed_by, vec!["ospf"]);
}

/// A VRRP address owner's virtual address is its own interface address:
/// still its address on that subnet. A virtual address elsewhere, in
/// another table, takes nothing from a box that owns the same address.
#[test]
fn a_virtual_address_that_is_the_owner_s_own_still_joins_it() {
    let vrrp = |vip: &str| {
        (
            "fhrp",
            vec![row(
                "show_vrrp",
                &[
                    ("interface", "Vlan10"),
                    ("group", "10"),
                    ("vip", vip),
                    ("proto", "vrrp"),
                ],
            )],
        )
    };
    let mut r1 = router("r1", &[("Vlan10", "10.0.0.1", "29", "")]);
    r1.tables
        .extend([vrrp("10.0.0.1")].map(|(k, v)| (k.to_string(), v)));
    let mut r2 = router("r2", &[("Vlan10", "10.0.0.2", "29", "")]);
    r2.tables
        .extend([vrrp("10.0.0.1")].map(|(k, v)| (k.to_string(), v)));
    r2.tables
        .insert("routing_neighbor".into(), vec![ospf("10.0.0.1", None)]);
    let g = build(&[r1, r2]);
    assert_eq!(
        l3_pairs(&g),
        vec![("R1".to_string(), "R2".to_string())],
        "{:#?}",
        g.l3
    );
    assert_eq!(g.l3[0].confidence, 1.0);

    let r5 = router("r5", &[("GigabitEthernet0/0", "10.1.1.1", "30", "X")]);
    let r6 = router("r6", &[("GigabitEthernet0/0", "10.1.1.2", "30", "X")]);
    let mut r7 = router("r7", &[("Vlan20", "10.1.1.2", "24", "")]);
    r7.tables
        .extend([vrrp("10.1.1.1")].map(|(k, v)| (k.to_string(), v)));
    let g = build(&[r5, r6, r7]);
    assert_eq!(
        l3_pairs(&g),
        vec![("R5".to_string(), "R6".to_string())],
        "{:#?}",
        g.l3
    );
}

/// The two members of a firewall HA pair, collected one by one, answer
/// with the same interface addresses: together they are one box on each
/// subnet, joined to the router beside them, never address space used
/// twice and never an adjacency to each other.
#[test]
fn an_ha_pair_s_shared_addresses_keep_it_on_its_subnets() {
    let ha = || {
        (
            "ha_pair",
            vec![
                row(
                    "get_system_ha_status",
                    &[("serial", "FAKEFGT0000001"), ("role", "primary")],
                ),
                row(
                    "get_system_ha_status",
                    &[("serial", "FAKEFGT0000002"), ("role", "secondary")],
                ),
            ],
        )
    };
    let addrs = || {
        (
            "ip_address",
            vec![
                row(
                    "get_system_interface",
                    &[
                        ("interface", "internal1"),
                        ("ip", "10.40.10.1"),
                        ("prefixlen", "24"),
                    ],
                ),
                row(
                    "get_system_interface",
                    &[
                        ("interface", "wan1"),
                        ("ip", "198.51.100.1"),
                        ("prefixlen", "30"),
                    ],
                ),
            ],
        )
    };
    let f1 = device(
        "fgt1",
        "fortios",
        vec![named("fgt1", "FAKEFGT0000001"), ha(), addrs()],
    );
    let f2 = device(
        "fgt2",
        "fortios",
        vec![named("fgt2", "FAKEFGT0000002"), ha(), addrs()],
    );
    let rtr = router("rtr", &[("GigabitEthernet0/0/1", "10.40.10.254", "24", "")]);
    let isp = router("isp", &[("GigabitEthernet0/0/0", "198.51.100.2", "30", "")]);
    let g = build(&[f1, f2, rtr, isp]);
    let want: Vec<(String, String)> = [
        ("FGT1", "ISP"),
        ("FGT1", "RTR"),
        ("FGT2", "ISP"),
        ("FGT2", "RTR"),
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    assert_eq!(l3_pairs(&g), want, "{:#?}", g.l3);
    assert!(
        finding(&g, "address_space_reused").is_empty(),
        "{:#?}",
        g.findings
    );
}

// ------------------------------------------------------------- identity

fn with_host(mut d: DeviceIn, host: &str) -> DeviceIn {
    d.host = host.into();
    d
}

fn addresses(rows: &[(&str, &str, &str)]) -> (&'static str, Vec<Row>) {
    (
        "ip_address",
        rows.iter()
            .map(|(i, ip, len)| {
                row(
                    "show_ip_interface_brief",
                    &[("interface", i), ("ip", ip), ("prefixlen", len)],
                )
            })
            .collect(),
    )
}

fn collected<'a>(g: &'a Graph, name: &str) -> Vec<&'a Node> {
    g.nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Collected && n.name == name)
        .collect()
}

/// One router reached on its loopback by one collection and on a VLAN
/// interface by another reads no serial and no MAC either time; the address
/// each collection reached it on is one the other lists as its own, so the
/// two are one box.
#[test]
fn one_box_reached_on_its_loopback_and_an_svi_is_one_node() {
    let own = || {
        addresses(&[
            ("Loopback0", "198.51.100.1", "32"),
            ("Vlan10", "192.0.2.1", "24"),
        ])
    };
    let name = || ("device", vec![row("show_version", &[("hostname", "R1")])]);
    let lo = with_host(
        device("r1-lo", "cisco_ios", vec![name(), own()]),
        "198.51.100.1",
    );
    let svi = with_host(
        device("r1-svi", "cisco_ios", vec![name(), own()]),
        "192.0.2.1",
    );
    let g = build(&[lo, svi]);
    let r1 = collected(&g, "R1");
    assert_eq!(r1.len(), 1, "{:#?}", g.nodes);
    assert_eq!(
        r1[0].device_ids,
        vec!["r1-lo".to_string(), "r1-svi".to_string()]
    );
}

/// A FortiGate HA pair whose members share their hostname, the cluster's
/// virtual MAC and every interface address: two boxes, since their serials
/// differ, and one HA cluster holding both.
#[test]
fn an_ha_pair_with_one_hostname_is_two_nodes_in_one_cluster() {
    let ha = || {
        (
            "ha_pair",
            vec![
                row(
                    "get_system_ha_status",
                    &[
                        ("kind", "HA A-P"),
                        ("member", "FGT-BR"),
                        ("serial", "FGTFAKE0000001"),
                        ("role", "primary"),
                    ],
                ),
                row(
                    "get_system_ha_status",
                    &[
                        ("kind", "HA A-P"),
                        ("member", "FGT-BR"),
                        ("serial", "FGTFAKE0000002"),
                        ("role", "secondary"),
                    ],
                ),
            ],
        )
    };
    let member = |id: &str, serial: &str, host: &str| {
        with_host(
            device(
                id,
                "fortios",
                vec![
                    (
                        "device",
                        vec![row(
                            "get_system_status",
                            &[("hostname", "FGT-BR"), ("serial", serial)],
                        )],
                    ),
                    (
                        "interface",
                        vec![row(
                            "get_system_interface",
                            &[("name", "port1"), ("mac", "00:09:0f:09:00:01")],
                        )],
                    ),
                    addresses(&[("port1", "192.0.2.1", "24"), ("mgmt", host, "24")]),
                    ha(),
                ],
            ),
            host,
        )
    };
    let g = build(&[
        member("fgt-a", "FGTFAKE0000001", "198.51.100.11"),
        member("fgt-b", "FGTFAKE0000002", "198.51.100.12"),
    ]);
    let fgts = collected(&g, "FGT-BR");
    assert_eq!(fgts.len(), 2, "{:#?}", g.nodes);
    let clusters: Vec<&Group> = g
        .groups
        .iter()
        .filter(|x| x.kind == GroupKind::HaCluster)
        .collect();
    assert_eq!(clusters.len(), 1, "{:#?}", g.groups);
    let mut nodes = clusters[0].nodes.clone();
    nodes.sort();
    let mut want: Vec<String> = fgts.iter().map(|n| n.id.clone()).collect();
    want.sort();
    assert_eq!(nodes, want);
    assert_eq!(clusters[0].name.as_deref(), Some("HA A-P"));
    // Each box is drawn as one of the pair, naming the other by its serial,
    // since both carry the one hostname.
    let view = crawl_view::view(&g);
    let fgt: Vec<_> = view
        .devices
        .iter()
        .filter(|d| d.hostname == "FGT-BR")
        .collect();
    assert_eq!(fgt.len(), 2);
    for d in fgt {
        let ha = d
            .details
            .ha
            .as_ref()
            .unwrap_or_else(|| panic!("{} drawn alone", d.hostname));
        assert_eq!(ha.kind, "ha_cluster");
        assert_eq!(ha.name.as_deref(), Some("HA A-P"));
        assert_eq!(ha.peers.len(), 1, "{ha:?}");
        let other = if d.serial.as_deref() == Some("FGTFAKE0000001") {
            "FGTFAKE0000002"
        } else {
            "FGTFAKE0000001"
        };
        assert!(ha.peers[0].contains(other), "{ha:?}");
    }
}

/// One HA status row with what the reader puts beside its columns.
fn ha_row(command: &str, cols: &[(&str, &str)], extra: &[(&str, &str)]) -> Row {
    let mut r = row(command, cols);
    for (k, v) in extra {
        r.extra.insert(k.to_string(), serde_json::json!(v));
    }
    r
}

/// A Palo Alto HA pair's `show high-availability state` names the peer by
/// its management address and no serial: the two firewalls, each
/// collected, are one HA cluster, each naming the other.
#[test]
fn a_palo_alto_ha_pair_without_serials_is_one_cluster_by_management_address() {
    let member = |id: &str, name: &str, own: &str, peer: &str, role: &str, peer_role: &str| {
        with_host(
            device(
                id,
                "panos",
                vec![
                    named(name, ""),
                    addresses(&[("management", own, "24")]),
                    (
                        "ha_pair",
                        vec![
                            ha_row(
                                "show_high_availability_state",
                                &[("kind", "ha"), ("member", "local"), ("role", role)],
                                &[("mgmt_ip", own)],
                            ),
                            ha_row(
                                "show_high_availability_state",
                                &[("kind", "ha"), ("member", "peer"), ("role", peer_role)],
                                &[("mgmt_ip", peer)],
                            ),
                        ],
                    ),
                ],
            ),
            own,
        )
    };
    let g = build(&[
        member(
            "pa-a",
            "PA-A",
            "198.51.100.21",
            "198.51.100.22",
            "active",
            "passive",
        ),
        member(
            "pa-b",
            "PA-B",
            "198.51.100.22",
            "198.51.100.21",
            "passive",
            "active",
        ),
    ]);
    let a = collected(&g, "PA-A");
    let b = collected(&g, "PA-B");
    assert_eq!((a.len(), b.len()), (1, 1), "{:#?}", g.nodes);
    let clusters: Vec<&Group> = g
        .groups
        .iter()
        .filter(|x| x.kind == GroupKind::HaCluster)
        .collect();
    assert_eq!(clusters.len(), 1, "{:#?}", g.groups);
    let mut want = vec![a[0].id.clone(), b[0].id.clone()];
    want.sort();
    assert_eq!(clusters[0].nodes, want);
    let view = crawl_view::view(&g);
    for (me, other) in [("PA-A", "PA-B"), ("PA-B", "PA-A")] {
        let d = view.devices.iter().find(|d| d.hostname == me).unwrap();
        let ha = d
            .details
            .ha
            .as_ref()
            .unwrap_or_else(|| panic!("{me} drawn alone"));
        assert_eq!(ha.kind, "ha_cluster");
        assert_eq!(ha.peers, vec![other.to_string()], "{ha:?}");
    }
}

/// An ASA failover pair on a release whose `show failover` prints no
/// serials, collected on its active unit only: one HA cluster of that one
/// box, its peer named by the address the other unit holds.
#[test]
fn an_asa_failover_pair_without_serials_names_its_uncollected_peer() {
    let fw = with_host(
        device(
            "fw-a",
            "cisco_asa",
            vec![
                named("FW-A", ""),
                addresses(&[
                    ("inside", "192.0.2.1", "24"),
                    ("outside", "198.51.100.1", "24"),
                ]),
                (
                    "ha_pair",
                    vec![
                        ha_row(
                            "show_failover",
                            &[
                                ("kind", "failover"),
                                ("member", "Primary"),
                                ("role", "Active"),
                            ],
                            &[("addresses", "192.0.2.1, 198.51.100.1")],
                        ),
                        ha_row(
                            "show_failover",
                            &[
                                ("kind", "failover"),
                                ("member", "Secondary"),
                                ("role", "Standby Ready"),
                            ],
                            &[("addresses", "192.0.2.2, 198.51.100.2")],
                        ),
                    ],
                ),
            ],
        ),
        "192.0.2.1",
    );
    let g = build(&[fw]);
    let clusters: Vec<&Group> = g
        .groups
        .iter()
        .filter(|x| x.kind == GroupKind::HaCluster)
        .collect();
    assert_eq!(clusters.len(), 1, "{:#?}", g.groups);
    assert_eq!(clusters[0].name.as_deref(), Some("failover"));
    let view = crawl_view::view(&g);
    let d = view.devices.iter().find(|d| d.hostname == "FW-A").unwrap();
    let ha = d.details.ha.as_ref().expect("FW-A drawn alone");
    assert_eq!(ha.peers, vec!["192.0.2.2".to_string()], "{ha:?}");
}

/// A virtual appliance cloned into a second site carries the same name and
/// the same serial as the first; the two sites' names say they are two boxes.
#[test]
fn a_clone_with_the_same_serial_in_another_site_is_another_box() {
    let fw = |id: &str, fqdn: &str| {
        device(
            id,
            "fortios",
            vec![(
                "device",
                vec![row(
                    "get_system_status",
                    &[("hostname", fqdn), ("serial", "FGVMFAKE000001")],
                )],
            )],
        )
    };
    let g = build(&[
        fw("fw-a", "fw1.site-a.example.net"),
        fw("fw-b", "fw1.site-b.example.net"),
    ]);
    let n = g
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Collected)
        .count();
    assert_eq!(n, 2, "{:#?}", g.nodes);
}

/// A serial two kinds of box both report is not one box: a switch and a
/// firewall are never merged, whatever they share.
#[test]
fn boxes_of_another_kind_never_merge_on_a_serial() {
    let a = device(
        "sw",
        "cisco_ios",
        vec![(
            "device",
            vec![row(
                "show_version",
                &[
                    ("hostname", "SW1"),
                    ("serial", "FAKEDUP0001"),
                    ("model", "WS-C2960X-24TS-L"),
                ],
            )],
        )],
    );
    let b = device(
        "fw",
        "fortios",
        vec![(
            "device",
            vec![row(
                "get_system_status",
                &[
                    ("hostname", "FW1"),
                    ("serial", "FAKEDUP0001"),
                    ("model", "FortiGate-100F"),
                ],
            )],
        )],
    );
    let g = build(&[a, b]);
    assert_eq!(
        g.nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Collected)
            .count(),
        2,
        "{:#?}",
        g.nodes
    );
}

/// Two leaves that read no serial both carry the fabric's anycast gateway
/// MAC on their VLAN interfaces, the vPC system MAC and an HSRP MAC: none
/// of them says which box it is, so the leaves stay two, and a neighbour
/// naming the vPC MAC as its chassis is neither of them.
#[test]
fn virtual_and_anycast_macs_never_identify() {
    let leaf = |id: &str, name: &str| {
        device(
            id,
            "cisco_nxos",
            vec![
                ("device", vec![row("show_version", &[("hostname", name)])]),
                (
                    "interface",
                    vec![
                        row(
                            "show_interface",
                            &[("name", "Vlan10"), ("mac", "2020.0000.00aa")],
                        ),
                        row(
                            "show_interface",
                            &[("name", "port-channel10"), ("mac", "0023.04ee.be01")],
                        ),
                        row(
                            "show_interface",
                            &[("name", "Vlan20"), ("mac", "0000.0c9f.f014")],
                        ),
                    ],
                ),
            ],
        )
    };
    let acc = device(
        "acc",
        "cisco_ios",
        vec![
            named("acc", "FAKEACC00001"),
            (
                "neighbor",
                vec![row(
                    "show_lldp_neighbors_detail",
                    &[
                        ("local_if", "Gi1/0/49"),
                        ("rem_sysname", "vpc-domain"),
                        ("rem_chassis_id", "0023.04ee.be01"),
                        ("rem_port_id", "Eth1/1"),
                        ("proto", "lldp"),
                    ],
                )],
            ),
        ],
    );
    let g = build(&[leaf("l1", "LEAF1"), leaf("l2", "LEAF2"), acc]);
    assert_eq!(
        (collected(&g, "LEAF1").len(), collected(&g, "LEAF2").len()),
        (1, 1),
        "{:#?}",
        g.nodes
    );
    let leaves: Vec<String> = g
        .nodes
        .iter()
        .filter(|n| n.name.starts_with("LEAF"))
        .map(|n| n.id.clone())
        .collect();
    assert!(
        !g.links
            .iter()
            .any(|l| leaves.contains(&l.a.node) || leaves.contains(&l.b.node)),
        "{:#?}",
        g.links
    );
}

/// A stack of four is one node and one stack group; an HA cluster and a vPC
/// pair are groups of their own kinds, each over the nodes it holds.
#[test]
fn stacks_ha_clusters_and_pairs_are_three_groupings() {
    let member = |n: &str, serial: &str| {
        row(
            "show_switch",
            &[
                ("member", n),
                ("role", if n == "1" { "active" } else { "member" }),
                ("serial", serial),
                ("model", "C9300-48P"),
            ],
        )
    };
    let stack = device(
        "stk",
        "cisco_ios",
        vec![
            named("stk", "FAKESTK00001"),
            (
                "ha_pair",
                vec![
                    member("1", "FAKESTK00001"),
                    member("2", "FAKESTK00002"),
                    member("3", "FAKESTK00003"),
                    member("4", "FAKESTK00004"),
                ],
            ),
        ],
    );
    let vpc = |id: &str, serial: &str, peer: &str| {
        let mut r = row("show_vpc", &[("kind", "vpc"), ("peer_link", "Po1")]);
        r.extra.insert("peer".into(), serde_json::json!(peer));
        let mut d = device(
            id,
            "cisco_nxos",
            vec![named(id, serial), ("ha_pair", vec![r])],
        );
        d.host = match id {
            "n1" => "192.0.2.201".into(),
            _ => "192.0.2.202".into(),
        };
        d
    };
    let g = build(&[
        stack,
        vpc("n1", "FAKEN9K00001", "192.0.2.202"),
        vpc("n2", "FAKEN9K00002", "192.0.2.201"),
    ]);
    let stacks: Vec<&Group> = g
        .groups
        .iter()
        .filter(|x| x.kind == GroupKind::Stack)
        .collect();
    assert_eq!(stacks.len(), 1, "{:#?}", g.groups);
    assert_eq!((stacks[0].nodes.len(), stacks[0].members.len()), (1, 4));
    let pairs: Vec<&Group> = g
        .groups
        .iter()
        .filter(|x| x.kind == GroupKind::Mlag)
        .collect();
    assert_eq!(
        pairs.len(),
        1,
        "one vPC domain, seen from both peers: {:#?}",
        g.groups
    );
    assert_eq!(pairs[0].nodes.len(), 2);
    assert!(g.groups.iter().all(|x| x.kind != GroupKind::HaCluster));
    // The vPC peers are each drawn as one of the pair; the stack is not.
    let view = crawl_view::view(&g);
    let ha_of = |name: &str| {
        view.devices
            .iter()
            .find(|d| d.hostname == name)
            .and_then(|d| d.details.ha.clone())
    };
    let n1 = ha_of("N1").expect("N1 is one of a vPC pair");
    assert_eq!(
        (n1.kind.as_str(), n1.name.as_deref()),
        ("mlag", Some("vpc"))
    );
    assert_eq!(n1.peers, ["N2"]);
    assert_eq!(ha_of("N2").expect("N2 too").peers, ["N1"]);
    assert!(ha_of("STK").is_none());
}

/// A chassis's supervisors and line cards, and a Nexus's fabric
/// extenders, each carry a serial in `ha_pair`: parts of one box, never
/// an HA cluster of it, so the box is not drawn as one of a pair.
#[test]
fn modules_and_fabric_extenders_are_no_ha_cluster() {
    let module = |cmd: &str, slot: &str, serial: &str| {
        row(
            cmd,
            &[("member", slot), ("serial", serial), ("model", "FAKE-MOD")],
        )
    };
    let chassis = device(
        "c9400",
        "cisco_ios",
        vec![
            named("c9400", "FAKECHS00001"),
            (
                "ha_pair",
                vec![
                    module("show_module", "1", "FAKEMOD00001"),
                    module("show_module", "3", "FAKEMOD00003"),
                    module("show_module", "4", "FAKEMOD00004"),
                ],
            ),
        ],
    );
    let nexus = device(
        "n5k",
        "cisco_nxos",
        vec![
            named("n5k", "FAKEN5K00001"),
            (
                "ha_pair",
                vec![
                    module("show_fex", "101", "FAKEFEX00101"),
                    module("show_fex", "102", "FAKEFEX00102"),
                ],
            ),
        ],
    );
    let g = build(&[chassis, nexus]);
    assert!(
        g.groups.iter().all(|x| x.kind != GroupKind::HaCluster),
        "{:#?}",
        g.groups
    );
    let view = crawl_view::view(&g);
    for d in &view.devices {
        assert!(d.details.ha.is_none(), "{} drawn as a pair", d.hostname);
    }
}

/// A Cumulus MLAG pair (`net show clag`) is a pair like vPC and MLAG: the
/// two switches, each collected, one pair group, each naming the other by
/// the backup address the peer holds.
#[test]
fn a_cumulus_clag_pair_is_a_pair() {
    let leaf = |id: &str, own: &str, peer: &str, role: &str| {
        let clag = |member: &str, r: &str| {
            ha_row(
                "net_show_clag",
                &[("member", member), ("role", r)],
                &[("peer_address", peer), ("peer_link", "peerlink.4094")],
            )
        };
        with_host(
            device(
                id,
                "cumulus",
                vec![
                    named(id, ""),
                    addresses(&[("eth0", own, "24")]),
                    (
                        "ha_pair",
                        vec![
                            clag("this", role),
                            clag(
                                "peer",
                                if role == "primary" {
                                    "secondary"
                                } else {
                                    "primary"
                                },
                            ),
                        ],
                    ),
                ],
            ),
            own,
        )
    };
    let g = build(&[
        leaf("leaf-a", "198.51.100.31", "198.51.100.32", "primary"),
        leaf("leaf-b", "198.51.100.32", "198.51.100.31", "secondary"),
    ]);
    let pairs: Vec<&Group> = g
        .groups
        .iter()
        .filter(|x| x.kind == GroupKind::Mlag)
        .collect();
    assert_eq!(pairs.len(), 1, "{:#?}", g.groups);
    assert_eq!(pairs[0].nodes.len(), 2, "{:#?}", g.groups);
    assert!(g.groups.iter().all(|x| x.kind != GroupKind::HaCluster));
    let view = crawl_view::view(&g);
    let ha = view
        .devices
        .iter()
        .find(|d| d.hostname == "LEAF-A")
        .and_then(|d| d.details.ha.clone())
        .expect("LEAF-A is one of an MLAG pair");
    assert_eq!(ha.kind, "mlag");
    assert_eq!(ha.peers, ["LEAF-B"]);
}

// ------------------------------------------------------------- endpoints

fn mt(mac: &str, port: &str) -> Row {
    row(
        "show_mac_address_table",
        &[
            ("vlan", "10"),
            ("mac", mac),
            ("interface", port),
            ("type", "DYNAMIC"),
        ],
    )
}

fn base(id: &str, serial: &str, mac: &str) -> (&'static str, Vec<Row>) {
    (
        "device",
        vec![row(
            "show_version",
            &[
                ("hostname", &id.to_uppercase()),
                ("serial", serial),
                ("base_mac", mac),
            ],
        )],
    )
}

/// FastIron names a port `10GigabitEthernet1/2/1` in `show interfaces` and
/// in what it advertises over LLDP, and `1/2/1` in its brief listing and
/// its MAC table. The uplink the core hears is the port the MAC table
/// writes `1/2/1`: what is learned there is the core's world, never a host
/// on the access switch, and a host is on its port by the interface
/// table's long name.
#[test]
fn a_fastiron_uplink_in_its_short_name_holds_no_hosts() {
    let ifs = |cmd: &str, names: &[&str]| -> Vec<Row> {
        names.iter().map(|n| row(cmd, &[("name", n)])).collect()
    };
    let mut interfaces = ifs(
        "show_interfaces",
        &["GigabitEthernet1/1/1", "10GigabitEthernet1/2/1"],
    );
    interfaces.extend(ifs("show_interfaces_brief", &["1/1/1", "1/2/1"]));
    let icx = device(
        "icx",
        "ruckus_icx",
        vec![
            base("icx", "FAKEICX00001", "0000.0000.1c01"),
            ("interface", interfaces),
            (
                "mac_table",
                vec![mt("0000.0000.c00a", "1/2/1"), mt("0000.0000.0041", "1/1/1")],
            ),
        ],
    );
    let core = device(
        "core",
        "hpe_comware",
        vec![
            base("core", "FAKECORE0001", "0000.0000.c001"),
            (
                "interface",
                ifs("display_interface_brief", &["Ten-GigabitEthernet1/0/4"]),
            ),
            (
                "neighbor",
                vec![lldp(
                    "Ten-GigabitEthernet1/0/4",
                    "ICX",
                    "10GigabitEthernet1/2/1",
                )],
            ),
        ],
    );
    let g = build(&[icx, core]);
    let placed: Vec<(String, String, String)> = g
        .endpoints
        .iter()
        .map(|e| {
            (
                e.mac.clone(),
                g.node(&e.switch).unwrap().name.clone(),
                e.port.clone(),
            )
        })
        .collect();
    assert!(
        placed.iter().all(|(m, _, _)| m != "00000000c00a"),
        "the core's MAC on the uplink is no host: {placed:?}"
    );
    assert!(
        placed
            .iter()
            .any(|(m, sw, p)| m == "000000000041" && sw == "ICX" && p == "GigabitEthernet1/1/1"),
        "{placed:?}"
    );
}

/// A host learned on an edge port of two switches, behind something
/// neither reports, is placed once: where the fewest MACs are learned, and
/// between ports alike, on the switch farthest from the spanning-tree root.
#[test]
fn a_mac_seen_on_two_edge_ports_is_placed_once() {
    let root = device(
        "dist",
        "cisco_ios",
        vec![
            base("dist", "FAKEDIST0001", "0000.0000.d001"),
            ("neighbor", vec![lldp("Gi1/0/1", "ACC1", "Gi1/0/48")]),
            (
                "stp",
                vec![row(
                    "show_spanning_tree",
                    &[
                        ("instance", "10"),
                        ("root_bridge", "0000.0000.d001"),
                        ("interface", "Gi1/0/1"),
                        ("role", "desg"),
                    ],
                )],
            ),
            ("mac_table", vec![mt("0000.0000.0a01", "Gi1/0/20")]),
        ],
    );
    let acc1 = device(
        "acc1",
        "cisco_ios",
        vec![
            base("acc1", "FAKEACC10001", "0000.0000.a101"),
            (
                "neighbor",
                vec![
                    lldp("Gi1/0/48", "DIST", "Gi1/0/1"),
                    lldp("Gi1/0/47", "ACC2", "Gi1/0/48"),
                ],
            ),
            (
                "mac_table",
                vec![
                    mt("0000.0000.0b01", "Gi1/0/5"),
                    mt("0000.0000.0b02", "Gi1/0/5"),
                    mt("0000.0000.0b03", "Gi1/0/6"),
                ],
            ),
        ],
    );
    let acc2 = device(
        "acc2",
        "cisco_ios",
        vec![
            base("acc2", "FAKEACC20001", "0000.0000.a201"),
            ("neighbor", vec![lldp("Gi1/0/48", "ACC1", "Gi1/0/47")]),
            (
                "mac_table",
                vec![
                    mt("0000.0000.0a01", "Gi1/0/9"),
                    mt("0000.0000.0b01", "Gi1/0/7"),
                    mt("0000.0000.0b03", "Gi1/0/8"),
                    mt("0000.0000.0b09", "Gi1/0/8"),
                ],
            ),
        ],
    );
    let g = build(&[root, acc1, acc2]);
    let at = |m: &str| -> Vec<(String, String)> {
        g.endpoints
            .iter()
            .filter(|e| e.mac == m)
            .map(|e| (g.node(&e.switch).unwrap().name.clone(), e.port.clone()))
            .collect()
    };
    // Alone on a port on DIST and on ACC2: ACC2 is two hops from the root.
    assert_eq!(
        at("000000000a01"),
        vec![("ACC2".to_string(), "GigabitEthernet1/0/9".to_string())]
    );
    // Two MACs on ACC1 Gi1/0/5, one on ACC2 Gi1/0/7: the quieter port.
    assert_eq!(
        at("000000000b01"),
        vec![("ACC2".to_string(), "GigabitEthernet1/0/7".to_string())]
    );
    // One on ACC1 Gi1/0/6, two on ACC2 Gi1/0/8.
    assert_eq!(
        at("000000000b03"),
        vec![("ACC1".to_string(), "GigabitEthernet1/0/6".to_string())]
    );
}

/// A MAC that several boxes share by design names none of them: a
/// firewall cluster's virtual MAC (FortiGate FGCP, PAN-OS HA, SRX), a
/// virtual router's (VRRP, HSRP) and a vPC domain's system MAC are each
/// learned on a switch port alone, and none of them is placed there as a
/// host. A real host beside them still is.
#[test]
fn a_mac_shared_by_design_is_never_placed_as_a_host() {
    let shared = [
        "0009.0f09.0003",
        "001b.1700.0110",
        "0010.dbff.2001",
        "0000.5e00.0101",
        "0000.0c07.ac0a",
        "0023.04ee.be05",
    ];
    let mut table: Vec<Row> = shared
        .iter()
        .enumerate()
        .map(|(i, m)| mt(m, &format!("Gi1/0/{}", i + 1)))
        .collect();
    table.push(mt("0000.0000.0e01", "Gi1/0/20"));
    let acc = device(
        "acc",
        "cisco_ios",
        vec![
            base("acc", "FAKEACC00001", "0000.0000.a001"),
            ("mac_table", table),
        ],
    );
    let g = build(&[acc]);
    for m in shared {
        let m = corelens_topology::ifname::mac(m).unwrap();
        assert!(
            !g.endpoints.iter().any(|e| e.mac == m),
            "{m} was placed as a host: {:#?}",
            g.endpoints
        );
    }
    assert!(
        g.endpoints.iter().any(|e| e.mac == "000000000e01"),
        "{:#?}",
        g.endpoints
    );
}

/// A host the access switch has aged out, still learned upstream on the
/// distribution switch's port to that access switch, is not placed on the
/// distribution switch nor on the router's VLAN interface: it is unplaced,
/// with where it was seen in transit.
#[test]
fn a_mac_seen_only_upstream_is_unplaced() {
    let mut dist = device(
        "dist",
        "cisco_ios",
        vec![
            named("dist", "FAKEDIST0001"),
            ("neighbor", vec![lldp("Gi1/0/1", "ACC1", "Gi1/0/48")]),
            ("mac_table", vec![mt("0000.0000.0c01", "Gi1/0/1")]),
            (
                "arp",
                vec![row(
                    "show_ip_arp",
                    &[
                        ("ip", "192.0.2.50"),
                        ("mac", "0000.0000.0c01"),
                        ("interface", "Vlan10"),
                    ],
                )],
            ),
        ],
    );
    dist.role = Some("router".into());
    let acc1 = device(
        "acc1",
        "cisco_ios",
        vec![
            named("acc1", "FAKEACC10001"),
            ("neighbor", vec![lldp("Gi1/0/48", "DIST", "Gi1/0/1")]),
        ],
    );
    let g = build(&[dist, acc1]);
    assert!(
        !g.endpoints.iter().any(|e| e.mac == "000000000c01"),
        "{:#?}",
        g.endpoints
    );
    let u: Vec<&Unplaced> = g
        .unplaced
        .iter()
        .filter(|u| u.mac == "000000000c01")
        .collect();
    assert_eq!(u.len(), 1, "{:#?}", g.unplaced);
    assert_eq!(u[0].ip.as_deref(), Some("192.0.2.50"));
    assert_eq!(
        u[0].seen_on,
        vec![(
            node(&g, "DIST").id.clone(),
            "GigabitEthernet1/0/1".to_string()
        )]
    );
}

/// A port with a crowd of VMware and KVM MACs behind it and no neighbour
/// is a hypervisor, not an unmanaged switch; one with ordinary MACs is
/// still an unknown switch.
#[test]
fn a_port_crowded_with_virtual_machines_is_a_hypervisor() {
    let sw = device(
        "sw1",
        "cisco_ios",
        vec![
            named("sw1", "FAKESW100001"),
            (
                "mac_table",
                vec![
                    mt("0050.5600.0001", "Gi1/0/10"),
                    mt("0050.5600.0002", "Gi1/0/10"),
                    mt("000c.2900.0003", "Gi1/0/10"),
                    mt("5254.0000.0004", "Gi1/0/10"),
                    mt("0000.0000.0e01", "Gi1/0/11"),
                    mt("0000.0000.0e02", "Gi1/0/11"),
                    mt("0000.0000.0e03", "Gi1/0/11"),
                ],
            ),
        ],
    );
    let g = build(&[sw]);
    let hv: Vec<&Node> = g
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::UnknownSwitch && n.role.as_deref() == Some("hypervisor"))
        .collect();
    assert_eq!(hv.len(), 1, "{:#?}", g.nodes);
    assert!(
        hv[0].name.contains("GigabitEthernet1/0/10"),
        "{}",
        hv[0].name
    );
    let sw_like: Vec<&Node> = g
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::UnknownSwitch && n.role.as_deref() == Some("switch"))
        .collect();
    assert_eq!(sw_like.len(), 1);
    assert!(sw_like[0].name.contains("GigabitEthernet1/0/11"));
}

/// An ESXi host that sends CDP is the neighbour on its port, and the MACs
/// learned there are its virtual machines, placed on that port rather than
/// thrown away as the far side of a cable; the host is marked a hypervisor.
#[test]
fn a_hypervisor_that_sends_cdp_is_named_by_it_and_keeps_its_vms() {
    let esx = row(
        "show_cdp_neighbors_detail",
        &[
            ("local_if", "Gi1/0/12"),
            ("rem_sysname", "esx-01"),
            ("rem_port_id", "vmnic0"),
            ("rem_platform", "VMware ESX"),
            ("rem_caps", "Switch"),
            ("proto", "cdp"),
        ],
    );
    let sw = device(
        "sw1",
        "cisco_ios",
        vec![
            named("sw1", "FAKESW100001"),
            ("neighbor", vec![esx]),
            (
                "mac_table",
                vec![
                    mt("0050.5600.0011", "Gi1/0/12"),
                    mt("0050.5600.0012", "Gi1/0/12"),
                    mt("0050.5600.0013", "Gi1/0/12"),
                    mt("0050.5600.0014", "Gi1/0/12"),
                ],
            ),
        ],
    );
    let g = build(&[sw]);
    let host = node(&g, "esx-01");
    assert_eq!(host.role.as_deref(), Some("hypervisor"), "{host:#?}");
    let vms: Vec<&Endpoint> = g
        .endpoints
        .iter()
        .filter(|e| e.port == "GigabitEthernet1/0/12")
        .collect();
    assert_eq!(vms.len(), 4, "{:#?}", g.endpoints);
}

/// A locally administered MAC — a phone's private Wi-Fi address — is
/// placed where it is learned and marked as such; a burned-in one is not.
#[test]
fn a_randomised_mac_is_placed_and_marked() {
    let sw = device(
        "sw1",
        "cisco_ios",
        vec![
            named("sw1", "FAKESW100001"),
            (
                "mac_table",
                vec![
                    mt("6a1f.2b3c.4d5e", "Gi1/0/3"),
                    mt("0000.0000.0f01", "Gi1/0/4"),
                ],
            ),
        ],
    );
    let g = build(&[sw]);
    let e = |m: &str| {
        g.endpoints
            .iter()
            .find(|e| e.mac == m)
            .unwrap_or_else(|| panic!("{m}: {:#?}", g.endpoints))
    };
    assert!(e("6a1f2b3c4d5e").randomized);
    assert!(!e("000000000f01").randomized);
}

// ------------------------------------------------------- last resort

fn described(names: &[(&str, &str)]) -> (&'static str, Vec<Row>) {
    (
        "interface",
        names
            .iter()
            .map(|(n, d)| row("show_interfaces", &[("name", n), ("descr", d)]))
            .collect(),
    )
}

/// With CDP and LLDP off, a description that names the far device and port
/// by the pattern the user gave is a link, marked as read from a
/// description and below every protocol's confidence; one naming a device
/// or a port nobody collected is no link, and without a pattern nothing
/// is read from descriptions at all.
#[test]
fn a_description_names_a_link_only_where_the_device_and_port_exist() {
    let sw1 = device(
        "sw1",
        "cisco_ios",
        vec![
            named("sw1", "FAKESW100001"),
            described(&[
                ("GigabitEthernet1/0/24", "TO SW2 Gi1/0/1"),
                ("GigabitEthernet1/0/23", "TO SW9 Gi1/0/1"),
                ("GigabitEthernet1/0/22", "TO SW2 Gi1/0/99"),
            ]),
        ],
    );
    let sw2 = device(
        "sw2",
        "cisco_ios",
        vec![
            named("sw2", "FAKESW200001"),
            ifaces(&["GigabitEthernet1/0/1", "GigabitEthernet1/0/2"]),
        ],
    );
    assert!(build(&[sw1.clone(), sw2.clone()]).links.is_empty());
    let opts = BuildOptions {
        description_pattern: Some(r"^TO (?P<device>\S+) (?P<port>\S+)".into()),
        manual_links: vec![],
    };
    let g = build_with(&[sw1, sw2], &opts);
    let ls = links_between(&g, "SW1", "SW2");
    assert_eq!(ls.len(), 1, "{:#?}", g.links);
    assert_eq!(ls[0].kind, LinkKind::Description);
    assert!(
        ls[0].confidence < 0.6,
        "below a MAC-table inference: {}",
        ls[0].confidence
    );
    assert_eq!(
        (
            port_of(&g, ls[0], "SW1").as_deref(),
            port_of(&g, ls[0], "SW2").as_deref()
        ),
        (Some("GigabitEthernet1/0/24"), Some("GigabitEthernet1/0/1"))
    );
    assert!(
        ls[0].evidence[0].note.contains("TO SW2 Gi1/0/1"),
        "{:?}",
        ls[0].evidence
    );
    assert_eq!(
        g.links.len(),
        1,
        "no device SW9, no port Gi1/0/99: {:#?}",
        g.links
    );
}

/// A description never beats a neighbour protocol: where LLDP already
/// cabled the port, a description naming something else draws nothing.
#[test]
fn a_description_never_beats_lldp() {
    let sw1 = device(
        "sw1",
        "cisco_ios",
        vec![
            named("sw1", "FAKESW100001"),
            described(&[("GigabitEthernet1/0/24", "TO SW3 Gi1/0/1")]),
            ("neighbor", vec![lldp("Gi1/0/24", "SW2", "Gi1/0/1")]),
        ],
    );
    let sw2 = device(
        "sw2",
        "cisco_ios",
        vec![
            named("sw2", "FAKESW200001"),
            ifaces(&["GigabitEthernet1/0/1"]),
            ("neighbor", vec![lldp("Gi1/0/1", "SW1", "Gi1/0/24")]),
        ],
    );
    let sw3 = device(
        "sw3",
        "cisco_ios",
        vec![
            named("sw3", "FAKESW300001"),
            ifaces(&["GigabitEthernet1/0/1"]),
        ],
    );
    let g = build_with(
        &[sw1, sw2, sw3],
        &BuildOptions {
            description_pattern: Some(r"^TO (?P<device>\S+) (?P<port>\S+)".into()),
            manual_links: vec![],
        },
    );
    assert_eq!(links_between(&g, "SW1", "SW2").len(), 1);
    assert!(links_between(&g, "SW1", "SW3").is_empty(), "{:#?}", g.links);
}

/// A link entered by hand replaces what discovery drew on either of its
/// ports and is marked as entered by hand; one naming a device the run
/// does not have is reported, not drawn.
#[test]
fn a_link_entered_by_hand_overrides_discovery() {
    let sw1 = device(
        "sw1",
        "cisco_ios",
        vec![
            named("sw1", "FAKESW100001"),
            ("neighbor", vec![lldp("Gi1/0/1", "SW2", "Gi1/0/1")]),
        ],
    );
    let sw2 = device(
        "sw2",
        "cisco_ios",
        vec![
            named("sw2", "FAKESW200001"),
            ("neighbor", vec![lldp("Gi1/0/1", "SW1", "Gi1/0/1")]),
        ],
    );
    let sw3 = device(
        "sw3",
        "cisco_ios",
        vec![
            named("sw3", "FAKESW300001"),
            ifaces(&["GigabitEthernet1/0/2"]),
        ],
    );
    let manual = |a: &str, ap: &str, b: &str, bp: &str| ManualLink {
        a: a.into(),
        a_port: ap.into(),
        b: b.into(),
        b_port: bp.into(),
    };
    let g = build_with(
        &[sw1, sw2, sw3],
        &BuildOptions {
            description_pattern: None,
            manual_links: vec![
                manual("SW1", "Gi1/0/1", "SW3", "Gi1/0/2"),
                manual("SW1", "Gi1/0/9", "SW7", "Gi1/0/1"),
            ],
        },
    );
    assert!(
        links_between(&g, "SW1", "SW2").is_empty(),
        "the hand-entered link takes SW1 Gi1/0/1: {:#?}",
        g.links
    );
    let ls = links_between(&g, "SW1", "SW3");
    assert_eq!(ls.len(), 1);
    assert_eq!(ls[0].kind, LinkKind::Manual);
    assert_eq!(
        (
            port_of(&g, ls[0], "SW1").as_deref(),
            port_of(&g, ls[0], "SW3").as_deref()
        ),
        (Some("GigabitEthernet1/0/1"), Some("GigabitEthernet1/0/2"))
    );
    assert_eq!(
        finding(&g, "manual_link_unknown").len(),
        1,
        "{:#?}",
        g.findings
    );
}

// ------------------------------------------------------ collection time

/// Forwarding tables read far apart in time may disagree about where a
/// MAC is; the graph says when they were.
#[test]
fn forwarding_tables_read_far_apart_are_reported() {
    let timed = |r: Row, at: i64| Row { at: Some(at), ..r };
    let a = device(
        "sw1",
        "cisco_ios",
        vec![
            named("sw1", "FAKESW100001"),
            (
                "mac_table",
                vec![timed(mt("0000.0000.1001", "Gi1/0/1"), 1_000_000)],
            ),
        ],
    );
    let b = device(
        "sw2",
        "cisco_ios",
        vec![
            named("sw2", "FAKESW200001"),
            (
                "mac_table",
                vec![timed(
                    mt("0000.0000.1002", "Gi1/0/1"),
                    1_000_000 + 20 * 60_000,
                )],
            ),
        ],
    );
    let near = device(
        "sw3",
        "cisco_ios",
        vec![
            named("sw3", "FAKESW300001"),
            (
                "mac_table",
                vec![timed(mt("0000.0000.1003", "Gi1/0/1"), 1_000_000 + 60_000)],
            ),
        ],
    );
    assert_eq!(
        finding(&build(&[a.clone(), b]), "forwarding_tables_apart").len(),
        1
    );
    assert!(finding(&build(&[a, near]), "forwarding_tables_apart").is_empty());
}

// ------------------------------------------------- review findings

/// A stale description never takes a port from the forwarding table: an
/// ASA that sends no LLDP, learned on SWA Gi1/0/5 by its interface MAC, is
/// placed there although Gi1/0/5's description names SWB Gi1/0/1, which
/// exists and is not cabled; the description draws nothing.
#[test]
fn a_description_never_beats_the_forwarding_table() {
    let swa = device(
        "swa",
        "cisco_ios",
        vec![
            named("swa", "FAKESWA00001"),
            described(&[("GigabitEthernet1/0/5", "TO SWB Gi1/0/1")]),
            ("mac_table", vec![mt("0000.0000.a5a1", "Gi1/0/5")]),
        ],
    );
    let swb = device(
        "swb",
        "cisco_ios",
        vec![
            named("swb", "FAKESWB00001"),
            ifaces(&["GigabitEthernet1/0/1"]),
        ],
    );
    let mut asa = device(
        "asa",
        "cisco_asa",
        vec![
            named("asa", "FAKEASA00001"),
            (
                "interface",
                vec![row(
                    "show_interface",
                    &[("name", "GigabitEthernet0/0"), ("mac", "0000.0000.a5a1")],
                )],
            ),
        ],
    );
    asa.role = Some("firewall".into());
    let opts = BuildOptions {
        description_pattern: Some(r"^TO (?P<device>\S+) (?P<port>\S+)".into()),
        manual_links: vec![],
    };
    let g = build_with(&[swa, swb, asa], &opts);
    let to_asa = links_between(&g, "SWA", "ASA");
    assert_eq!(to_asa.len(), 1, "{:#?}", g.links);
    assert_eq!(to_asa[0].kind, LinkKind::InferredMac);
    assert_eq!(
        port_of(&g, to_asa[0], "SWA").as_deref(),
        Some("GigabitEthernet1/0/5")
    );
    assert!(links_between(&g, "SWA", "SWB").is_empty(), "{:#?}", g.links);
}

/// Hosts learned only on a port whose neighbour nobody collected are behind
/// that neighbour, and are drawn there: neither lost nor hung off the
/// firewall's interface, and no unknown switch is made beside the
/// neighbour that announced itself.
#[test]
fn hosts_behind_a_neighbour_nobody_collected_are_placed_on_it() {
    let pcs = [
        "0000.0000.c101",
        "0000.0000.c102",
        "0000.0000.c103",
        "0000.0000.c104",
    ];
    let sw1 = device(
        "sw1",
        "cisco_ios",
        vec![
            named("sw1", "FAKESW100001"),
            ("neighbor", vec![lldp("Gi1/0/24", "SWX", "Gi0/1")]),
            ("mac_table", pcs.iter().map(|m| mt(m, "Gi1/0/24")).collect()),
        ],
    );
    let mut fw = device(
        "fw",
        "fortios",
        vec![
            named("fw", "FAKEFW000001"),
            (
                "arp",
                pcs.iter()
                    .enumerate()
                    .map(|(i, m)| {
                        row(
                            "get_system_arp",
                            &[
                                ("ip", &format!("192.0.2.{}", 100 + i)),
                                ("mac", m),
                                ("interface", "internal"),
                            ],
                        )
                    })
                    .collect(),
            ),
        ],
    );
    fw.role = Some("firewall".into());
    let g = build(&[sw1, fw]);
    let swx = node(&g, "SWX").id.clone();
    for m in [
        "00000000c101",
        "00000000c102",
        "00000000c103",
        "00000000c104",
    ] {
        let at: Vec<&Endpoint> = g.endpoints.iter().filter(|e| e.mac == m).collect();
        assert_eq!(at.len(), 1, "{m}: {:#?}", g.endpoints);
        assert_eq!(at[0].switch, swx, "{m}: {:#?}", at[0]);
        assert!(at[0].ip.is_some());
    }
    assert!(
        g.nodes.iter().all(|n| n.kind != NodeKind::UnknownSwitch),
        "{:#?}",
        g.nodes
    );
    assert!(g.unplaced.is_empty(), "{:#?}", g.unplaced);
    let v = crawl_view::view(&g);
    let drawn = v
        .devices
        .iter()
        .find(|d| d.hostname == "SWX")
        .unwrap_or_else(|| {
            panic!(
                "SWX is drawn with its hosts: {:?}",
                v.devices.iter().map(|d| &d.hostname).collect::<Vec<_>>()
            )
        });
    assert_eq!(drawn.attached.len(), 4, "{:#?}", drawn.attached);
}

/// One box collected over SSH on its loopback and through the SNMP
/// fallback on another address, with one serial both times, is one node:
/// the fallback's operating system names no family of its own. Cumulus
/// read through NVUE is the same system as Cumulus.
#[test]
fn a_box_read_once_over_snmp_is_still_one_box() {
    let ssh = with_host(
        device("sw-ssh", "cisco_ios", vec![named("sw1", "FAKESNMPSW01")]),
        "198.51.100.1",
    );
    let snmp = with_host(
        device("sw-snmp", "snmp", vec![named("sw1", "FAKESNMPSW01")]),
        "192.0.2.1",
    );
    let g = build(&[ssh, snmp]);
    assert_eq!(collected(&g, "SW1").len(), 1, "{:#?}", g.nodes);
    let a = with_host(
        device("leaf-a", "cumulus", vec![named("leaf1", "FAKECUMULUS1")]),
        "198.51.100.2",
    );
    let b = with_host(
        device(
            "leaf-b",
            "cumulus_nvue",
            vec![named("leaf1", "FAKECUMULUS1")],
        ),
        "192.0.2.2",
    );
    assert_eq!(collected(&build(&[a, b]), "LEAF1").len(), 1);
}

/// A link read from a description and one entered by hand say so in the
/// crawl view the review screen and the diagram read, rather than passing
/// for LLDP.
#[test]
fn description_and_hand_entered_links_are_marked_in_the_crawl_view() {
    use corelens_discover::types::Protocol;
    let sw1 = device(
        "sw1",
        "cisco_ios",
        vec![
            named("sw1", "FAKESW100001"),
            described(&[("GigabitEthernet1/0/24", "TO SW2 Gi1/0/1")]),
            ifaces(&["GigabitEthernet1/0/2"]),
        ],
    );
    let sw2 = device(
        "sw2",
        "cisco_ios",
        vec![
            named("sw2", "FAKESW200001"),
            ifaces(&["GigabitEthernet1/0/1"]),
        ],
    );
    let sw3 = device(
        "sw3",
        "cisco_ios",
        vec![
            named("sw3", "FAKESW300001"),
            ifaces(&["GigabitEthernet1/0/2"]),
        ],
    );
    let opts = BuildOptions {
        description_pattern: Some(r"^TO (?P<device>\S+) (?P<port>\S+)".into()),
        manual_links: vec![ManualLink {
            a: "SW1".into(),
            a_port: "Gi1/0/2".into(),
            b: "SW3".into(),
            b_port: "Gi1/0/2".into(),
        }],
    };
    let v = crawl_view::view(&build_with(&[sw1, sw2, sw3], &opts));
    let sw1 = v.devices.iter().find(|d| d.hostname == "SW1").unwrap();
    let by = |name: &str| {
        sw1.neighbors
            .iter()
            .find(|n| n.short_name == name)
            .unwrap_or_else(|| panic!("{name}: {:#?}", sw1.neighbors))
            .discovered_by
    };
    assert_eq!(by("SW2"), Protocol::Description);
    assert_eq!(by("SW3"), Protocol::Manual);
}

// ------------------------------------------------------- access points

/// An LLDP row for an access point: its name, chassis MAC, address (or
/// none) and its own port.
fn ap_lldp(local: &str, name: &str, chassis: &str, ip: &str) -> Row {
    let mut cols = vec![
        ("local_if", local),
        ("rem_sysname", name),
        ("rem_chassis_id", chassis),
        ("rem_port_id", "eth1"),
        ("rem_platform", "Wireless access point"),
        ("rem_caps", "W"),
        ("proto", "lldp"),
    ];
    if !ip.is_empty() {
        cols.push(("rem_mgmt_ip", ip));
    }
    row("show_lldp_neighbors_detail", &cols)
}

fn links_of<'a>(g: &'a Graph, id: &str) -> Vec<&'a Link> {
    g.links
        .iter()
        .filter(|l| l.a.node == id || l.b.node == id)
        .collect()
}

/// Two access switches with access points on their edge ports, several of
/// the access points left with one default name. Each access point's MAC is
/// also learned on the uplink between the switches. Every access point is a
/// node of its own with one cable, to the port it is plugged into: a shared
/// name joins nothing, and a MAC learned on an uplink places nothing.
#[test]
fn access_points_sharing_a_name_are_each_their_own_box_with_one_cable() {
    let aps = [
        ("sw-a", "Gi1/0/5", "ap-01", "0200.5e00.0a01", "192.0.2.101"),
        ("sw-a", "Gi1/0/6", "ap-01", "0200.5e00.0a02", "192.0.2.102"),
        ("sw-a", "Gi1/0/7", "ap-02", "0200.5e00.0a03", ""),
        ("sw-b", "Gi1/0/5", "ap-01", "0200.5e00.0a04", "192.0.2.104"),
        ("sw-b", "Gi1/0/6", "ap-01", "0200.5e00.0a05", ""),
    ];
    let switch = |id: &str, serial: &str, peer: &str| {
        let mut neighbours: Vec<Row> = aps
            .iter()
            .filter(|(sw, ..)| *sw == id)
            .map(|(_, port, name, mac, ip)| ap_lldp(port, name, mac, ip))
            .collect();
        neighbours.push(lldp("Gi1/0/48", peer, "Gi1/0/48"));
        let mut macs: Vec<Row> = Vec::new();
        for (sw, port, _, mac, _) in aps {
            // On its own switch at its edge port; on the other across the uplink.
            macs.push(mt(mac, if sw == id { port } else { "Gi1/0/48" }));
        }
        device(
            id,
            "cisco_ios",
            vec![
                named(id, serial),
                ifaces(&[
                    "GigabitEthernet1/0/5",
                    "GigabitEthernet1/0/6",
                    "GigabitEthernet1/0/7",
                    "GigabitEthernet1/0/48",
                ]),
                ("neighbor", neighbours),
                ("mac_table", macs),
            ],
        )
    };
    let g = build(&[
        switch("sw-a", "FAKESWA00001", "SW-B"),
        switch("sw-b", "FAKESWB00001", "SW-A"),
    ]);
    for (sw, port, name, mac, _) in aps {
        let m = mac.replace('.', "");
        let n = g
            .nodes
            .iter()
            .find(|n| n.macs.contains(&m))
            .unwrap_or_else(|| panic!("no node carries {mac}: {:#?}", g.nodes));
        assert_eq!(n.name, name);
        assert_eq!(n.macs.len(), 1, "{name} folded with another: {:?}", n.macs);
        let cables = links_of(&g, &n.id);
        assert_eq!(
            cables.len(),
            1,
            "{name} ({mac}) has {} links: {cables:#?}",
            cables.len()
        );
        let l = cables[0];
        let (sw_end, ap_end) = if l.a.node == n.id {
            (&l.b, &l.a)
        } else {
            (&l.a, &l.b)
        };
        assert_eq!(sw_end.node, node(&g, &sw.to_uppercase()).id);
        assert_eq!(
            sw_end.port.as_deref(),
            Some(format!("GigabitEthernet{}", &port[2..]).as_str())
        );
        assert_eq!(ap_end.port.as_deref(), Some("eth1"));
    }
    // The page reads the crawl view: every access point is a record of its
    // own there, each with its own chassis.
    let v = crawl_view::view(&g);
    let chassis: std::collections::BTreeSet<String> = v
        .devices
        .iter()
        .flat_map(|d| d.neighbors.iter())
        .filter(|n| n.short_name.starts_with("ap-"))
        .filter_map(|n| n.chassis_id.clone())
        .collect();
    assert_eq!(chassis.len(), aps.len(), "{chassis:?}");
}

/// Two access points share a default name and are told apart by their
/// MACs; a third switch hears that name over CDP with nothing else (no
/// address, no chassis). The name alone names neither of the two: the
/// third sighting is drawn as its own box, and each of the two keeps its
/// one cable.
#[test]
fn a_name_several_boxes_carry_alone_names_none_of_them() {
    let sw_a = device(
        "sw-a",
        "cisco_ios",
        vec![
            named("sw-a", "FAKESWA00003"),
            ifaces(&["GigabitEthernet1/0/5", "GigabitEthernet1/0/6"]),
            (
                "neighbor",
                vec![
                    ap_lldp("Gi1/0/5", "ap-01", "0200.5e00.0c01", "192.0.2.121"),
                    ap_lldp("Gi1/0/6", "ap-01", "0200.5e00.0c02", "192.0.2.122"),
                ],
            ),
        ],
    );
    let sw_b = device(
        "sw-b",
        "cisco_ios",
        vec![
            named("sw-b", "FAKESWB00003"),
            ifaces(&["GigabitEthernet1/0/9"]),
            (
                "neighbor",
                vec![cdp("Gi1/0/9", "ap-01", "GigabitEthernet0")],
            ),
        ],
    );
    let g = build(&[sw_a, sw_b]);
    let aps: Vec<&Node> = g.nodes.iter().filter(|n| n.name == "ap-01").collect();
    assert_eq!(
        aps.len(),
        3,
        "{:?}",
        aps.iter().map(|n| (&n.id, &n.macs)).collect::<Vec<_>>()
    );
    for n in aps {
        assert_eq!(links_of(&g, &n.id).len(), 1, "{:#?}", links_of(&g, &n.id));
    }
}

/// A controller's access points left with one default name, each on its
/// own switch port: one node and one cable each, never one node for the name.
#[test]
fn a_controller_s_access_points_sharing_a_name_are_not_one_node() {
    let ap = |ip: &str, mac: &str, sw: &str, port: &str| {
        row(
            "show_ap_summary",
            &[
                ("ap_name", "ap-01"),
                ("ap_ip", ip),
                ("ap_mac", mac),
                ("model", "AP-FAKE-1"),
                ("nbr_switch", sw),
                ("nbr_port", port),
                ("local_port", "eth1"),
            ],
        )
    };
    let wlc = device(
        "wlc",
        "cisco_wlc_aireos",
        vec![
            named("wlc", "FAKEWLC00001"),
            (
                "ap",
                vec![
                    ap("192.0.2.111", "0200.5e00.0b01", "SW-A", "Gi1/0/5"),
                    ap("192.0.2.112", "0200.5e00.0b02", "SW-A", "Gi1/0/6"),
                    ap("192.0.2.113", "0200.5e00.0b03", "SW-B", "Gi1/0/5"),
                ],
            ),
        ],
    );
    let sw = |id: &str, serial: &str| {
        device(
            id,
            "cisco_ios",
            vec![
                named(id, serial),
                ifaces(&["GigabitEthernet1/0/5", "GigabitEthernet1/0/6"]),
            ],
        )
    };
    let g = build(&[wlc, sw("sw-a", "FAKESWA00002"), sw("sw-b", "FAKESWB00002")]);
    let aps: Vec<&Node> = g.nodes.iter().filter(|n| n.name == "ap-01").collect();
    assert_eq!(
        aps.len(),
        3,
        "{:?}",
        aps.iter().map(|n| (&n.id, &n.macs)).collect::<Vec<_>>()
    );
    for n in aps {
        assert_eq!(n.macs.len(), 1, "{:?}", n.macs);
        assert_eq!(links_of(&g, &n.id).len(), 1, "{:#?}", links_of(&g, &n.id));
    }
}

// --------------------------------------------------- an address from ARP

/// The LLDP row of a switch that advertises no management address, as a
/// Catalyst reads a Juniper EX: only its chassis MAC.
fn silent_neighbour(chassis: &str) -> Row {
    row(
        "show_lldp_neighbors_detail",
        &[
            ("local_if", "Te1/0/9"),
            ("rem_sysname", "ex-sw-01"),
            ("rem_chassis_id", chassis),
            ("rem_port_id", "610"),
            ("rem_port_descr", "xe-0/1/0"),
            (
                "rem_platform",
                "Juniper Networks, Inc. ex2300-48t Ethernet Switch",
            ),
            ("rem_caps", "B,R"),
            ("proto", "lldp"),
        ],
    )
}

fn arp(ip: &str, mac: &str, vlan: &str) -> Row {
    row(
        "show_ip_arp",
        &[("ip", ip), ("mac", mac), ("interface", vlan)],
    )
}

/// A neighbour that advertises no management address takes the address
/// the switch's own ARP table has for its chassis MAC. Of two, the one on
/// the switch's own management subnet; the other is kept as a secondary.
/// The crawl view says the address came from ARP.
#[test]
fn a_neighbour_with_no_management_address_takes_one_from_arp() {
    let sw = with_host(
        device(
            "acc1",
            "cisco_ios",
            vec![
                named("acc1", "FAKEACC00001"),
                ifaces(&["TenGigabitEthernet1/0/9"]),
                addresses(&[("Vlan110", "192.0.2.10", "24")]),
                ("neighbor", vec![silent_neighbour("0200.5e00.532a")]),
                (
                    "arp",
                    vec![
                        arp("198.51.100.31", "0200.5e00.532a", "Vlan11"),
                        arp("192.0.2.32", "0200.5e00.532a", "Vlan110"),
                    ],
                ),
            ],
        ),
        "192.0.2.10",
    );
    let g = build(&[sw]);
    let ex = node(&g, "ex-sw-01");
    assert_eq!(ex.mgmt_ip.as_deref(), Some("192.0.2.32"), "{ex:#?}");
    let ips: Vec<(&str, bool)> = ex
        .addresses
        .iter()
        .map(|(ip, _, _, m)| (ip.as_str(), *m))
        .collect();
    assert_eq!(ips, vec![("192.0.2.32", true), ("198.51.100.31", false)]);
    let v = crawl_view::view(&g);
    let seen = v
        .not_visited
        .iter()
        .chain(v.devices.iter().flat_map(|d| d.neighbors.iter()))
        .find(|n| n.short_name == "ex-sw-01")
        .expect("ex-sw-01 in the view");
    assert_eq!(seen.addresses[0].ip, "192.0.2.32");
    assert_eq!(seen.address_source.as_deref(), Some("arp"));
}

/// The switch that hears the neighbour has no ARP entry for it (a layer-2
/// access switch); another collected device's ARP table has. With no
/// management subnet to choose by, the lowest address is taken.
#[test]
fn a_neighbour_s_address_comes_from_another_device_s_arp() {
    let acc = with_host(
        device(
            "acc1",
            "cisco_ios",
            vec![
                named("acc1", "FAKEACC00002"),
                ifaces(&["TenGigabitEthernet1/0/9"]),
                ("neighbor", vec![silent_neighbour("0200.5e00.532a")]),
            ],
        ),
        "203.0.113.10",
    );
    let core = with_host(
        device(
            "core1",
            "cisco_ios",
            vec![
                named("core1", "FAKECORE0001"),
                (
                    "arp",
                    vec![
                        arp("198.51.100.31", "0200.5e00.532a", "Vlan11"),
                        arp("192.0.2.32", "0200.5e00.532a", "Vlan110"),
                    ],
                ),
            ],
        ),
        "203.0.113.1",
    );
    let g = build(&[acc, core]);
    let ex = node(&g, "ex-sw-01");
    assert_eq!(ex.mgmt_ip.as_deref(), Some("192.0.2.32"), "{ex:#?}");
    assert!(ex.addresses.iter().any(|(ip, ..)| ip == "198.51.100.31"));
}

/// A routed port whose ARP table holds one other box's interface MAC is
/// cabled to that interface. One whose ARP table holds two or more boxes'
/// MACs is on a shared segment (a management VLAN through a switch), and
/// no cable is drawn from it to any of them.
#[test]
fn arp_on_a_routed_port_is_a_cable_only_where_it_names_one_box() {
    let iface = |name: &str, mac: &str| row("show_interfaces", &[("name", name), ("mac", mac)]);
    let arp_on = |port: &str, entries: &[(&str, &str)]| {
        (
            "arp",
            entries
                .iter()
                .map(|(ip, mac)| row("show_arp", &[("ip", ip), ("mac", mac), ("interface", port)]))
                .collect::<Vec<_>>(),
        )
    };
    let far = |id: &str, serial: &str, port: &str, mac: &str| {
        device(
            id,
            "cisco_iosxr",
            vec![named(id, serial), ("interface", vec![iface(port, mac)])],
        )
    };
    let b = far("r-b", "FAKEB1", "MgmtEth0/RSP0/CPU0/0", "02:00:00:00:00:b1");
    let c = far("r-c", "FAKEC1", "mgmt", "02:00:00:00:00:c1");
    let mine = |entries: &[(&str, &str)]| {
        device(
            "r-a",
            "cisco_viptela",
            vec![
                named("r-a", "FAKEA1"),
                ("interface", vec![iface("mgmt0", "02:00:00:00:00:a1")]),
                arp_on("mgmt0", entries),
            ],
        )
    };
    let from_a = |g: &Graph| {
        g.links
            .iter()
            .filter(|l| {
                l.kind == LinkKind::InferredMac && (l.a.node == "n-r-a" || l.b.node == "n-r-a")
            })
            .count()
    };
    let shared = build(&[
        mine(&[
            ("192.0.2.11", "02:00:00:00:00:b1"),
            ("192.0.2.12", "02:00:00:00:00:c1"),
        ]),
        b.clone(),
        c.clone(),
    ]);
    assert_eq!(from_a(&shared), 0, "{:#?}", shared.links);
    let one = build(&[mine(&[("192.0.2.11", "02:00:00:00:00:b1")]), b, c]);
    assert_eq!(from_a(&one), 1, "{:#?}", one.links);
}

/// A neighbour that names an NX-OS or IOS port by its SNMP ifIndex (the
/// LLDP port-ID subtype `local`, Junos's default) is looked up in that
/// switch's ifIndex table: NX-OS `show interface snmp-ifindex` gives it as
/// `ifmib`, IOS `show snmp mib ifmib ifindex` as `ifindex`.
#[test]
fn a_port_named_by_its_ifindex_is_found_on_nx_os_and_ios() {
    for (os, column, index, port) in [
        ("cisco_nxos", "ifmib", "440401920", "Ethernet9/1"),
        ("cisco_ios", "ifindex", "36", "GigabitEthernet3/0/28"),
    ] {
        let mut r = row(
            "show_interface_snmp_ifindex",
            &[(
                "name",
                if os == "cisco_nxos" {
                    "Eth9/1"
                } else {
                    "GigabitEthernet3/0/28"
                },
            )],
        );
        r.extra.insert(column.into(), serde_json::json!(index));
        let sw = device(
            "core",
            os,
            vec![named("core", "FAKECORE0001"), ("interface", vec![r])],
        );
        let edge = device(
            "edge",
            "juniper_junos",
            vec![
                named("edge", "FAKEEDGE0001"),
                ("neighbor", vec![lldp("ge-0/0/0", "CORE", index)]),
            ],
        );
        let g = build(&[sw, edge]);
        let ends: Vec<Option<String>> = g
            .links
            .iter()
            .map(|l| {
                if g.node(&l.a.node).unwrap().name == "CORE" {
                    l.a.port.clone()
                } else {
                    l.b.port.clone()
                }
            })
            .collect();
        assert_eq!(ends, vec![Some(port.to_string())], "{os}: {:#?}", g.links);
    }
}

// ------------------------------------------------------ the order given

/// The graph is the same whatever order the devices are given in: which
/// end of a cable two switches both report is written first, the order of
/// a link's evidence, and which of two tables is credited with a
/// neighbour's address do not follow which device was read first.
#[test]
fn the_graph_does_not_depend_on_the_order_the_devices_come_in() {
    let fw = device(
        "fw1",
        "fortios",
        vec![
            named("fw1", "FAKEFW10001"),
            (
                "ip_address",
                vec![row(
                    "get_system_interface",
                    &[
                        ("interface", "internal"),
                        ("ip", "198.51.100.1"),
                        ("prefixlen", "255.255.255.0"),
                    ],
                )],
            ),
            (
                "arp",
                vec![row(
                    "get_system_arp",
                    &[
                        ("ip", "198.51.100.50"),
                        ("mac", "02:5e:00:00:05:00"),
                        ("interface", "internal"),
                    ],
                )],
            ),
        ],
    );
    let neighbour = |local: &str, chassis: &str, name: &str, port: &str| {
        row(
            "show_lldp_neighbors_detail",
            &[
                ("local_if", local),
                ("rem_chassis_id", chassis),
                ("rem_sysname", name),
                ("rem_port_id", port),
                ("proto", "lldp"),
            ],
        )
    };
    let swa = device(
        "swa",
        "cisco_ios",
        vec![
            base("swa", "FAKESWA0001", "02:5e:00:00:0a:00"),
            ifaces(&["GigabitEthernet0/1", "GigabitEthernet0/8"]),
            (
                "neighbor",
                vec![
                    neighbour("Gi0/1", "02:5e:00:00:0b:00", "SWB", "Gi0/1"),
                    neighbour("Gi0/8", "02:5e:00:00:0f:00", "FW1", "internal2"),
                ],
            ),
            // A forwarding table that lists an address beside each MAC.
            (
                "mac_table",
                vec![row(
                    "show_mac_address_table",
                    &[
                        ("vlan", "1"),
                        ("mac", "02:5e:00:00:05:00"),
                        ("interface", "Gi0/1"),
                        ("type", "DYNAMIC"),
                    ],
                )],
            ),
            (
                "arp",
                vec![row(
                    "show_mac_address_table",
                    &[("ip", "198.51.100.50"), ("mac", "02:5e:00:00:05:00")],
                )],
            ),
        ],
    );
    let swb = device(
        "swb",
        "cisco_ios",
        vec![
            base("swb", "FAKESWB0001", "02:5e:00:00:0b:00"),
            ifaces(&["GigabitEthernet0/1", "GigabitEthernet0/9"]),
            (
                "neighbor",
                vec![
                    neighbour("Gi0/1", "02:5e:00:00:0a:00", "SWA", "Gi0/1"),
                    // Advertises no address: an ARP table gives it one.
                    neighbour("Gi0/9", "02:5e:00:00:05:00", "EDGE-SW", "port8"),
                ],
            ),
        ],
    );
    let first = build(&[fw.clone(), swa.clone(), swb.clone()]);
    assert_eq!(first.links.len(), 3, "{:#?}", first.links);
    assert_eq!(
        first
            .arp_addresses
            .values()
            .map(|e| e.command.as_str())
            .collect::<Vec<_>>(),
        vec!["get_system_arp"],
        "an ARP table is credited before a forwarding table that lists addresses"
    );
    for order in [
        [&fw, &swb, &swa],
        [&swa, &fw, &swb],
        [&swa, &swb, &fw],
        [&swb, &fw, &swa],
        [&swb, &swa, &fw],
    ] {
        let names: Vec<&str> = order.iter().map(|d| d.device_id.as_str()).collect();
        let again = build(&order.map(|d| d.clone()));
        assert_eq!(again, first, "given as {names:?}");
    }
}

// ------------------------------------------- forwarding tables per VLAN

fn mtv(mac: &str, port: &str, vlan: &str) -> Row {
    row(
        "show_mac_address_table",
        &[
            ("vlan", vlan),
            ("mac", mac),
            ("interface", port),
            ("type", "DYNAMIC"),
        ],
    )
}

/// One side of `x_and_y`.
struct Side<'a> {
    id: &'a str,
    own: &'a str,
    serial: &'a str,
    up: &'a str,
    far_mac: &'a str,
    host: &'a str,
    far_host: &'a str,
    far: (&'a str, &'a str),
}

/// Two collected switches, X's Gi1/0/1 facing Y's Gi1/0/48, each with a
/// host of its own on Gi1/0/5 and both tables complete in VLAN 10. With
/// `through_hub`, an unmanaged switch with a host of its own sits on that
/// path: each learns that host on its uplink. With `lldp_on`, each hears
/// the other there.
fn x_and_y(through_hub: bool, lldp_on: bool) -> Graph {
    let side = |s: Side| {
        let mut rows = vec![
            mtv(s.far_mac, s.up, "10"),
            mtv(s.far_host, s.up, "10"),
            mtv(s.host, "Gi1/0/5", "10"),
        ];
        if through_hub {
            rows.push(mtv("0000.0000.0b01", s.up, "10"));
        }
        let mut tables = vec![base(s.id, s.serial, s.own), ("mac_table", rows)];
        if lldp_on {
            tables.push(("neighbor", vec![lldp(s.up, s.far.0, s.far.1)]));
        }
        device(s.id, "cisco_ios", tables)
    };
    build(&[
        side(Side {
            id: "sw-x",
            own: "0000.0000.e001",
            serial: "FAKESWX00001",
            up: "Gi1/0/1",
            far_mac: "0000.0000.e002",
            host: "0000.0000.0a01",
            far_host: "0000.0000.0c01",
            far: ("SW-Y", "Gi1/0/48"),
        }),
        side(Side {
            id: "sw-y",
            own: "0000.0000.e002",
            serial: "FAKESWY00001",
            up: "Gi1/0/48",
            far_mac: "0000.0000.e001",
            host: "0000.0000.0c01",
            far_host: "0000.0000.0a01",
            far: ("SW-X", "Gi1/0/1"),
        }),
    ])
}

fn findings_of<'a>(g: &'a Graph, kind: &str) -> Vec<&'a Finding> {
    g.findings.iter().filter(|f| f.kind == kind).collect()
}

/// The union/intersection test, VLAN by VLAN: on one cable, what one end
/// learns on its port and what the other learns on its own are the two
/// sides of the network, which never share a MAC and, where both tables
/// are complete, together hold every MAC. A direct cable passes and is
/// drawn; with a host learned on both ends, something unmanaged joins the
/// two ports, which are no cable, and the review is told so.
#[test]
fn a_host_on_both_sides_of_a_forwarding_table_cable_is_a_hidden_segment() {
    let direct = x_and_y(false, false);
    let fdb: Vec<&Link> = direct
        .links
        .iter()
        .filter(|l| l.kind == LinkKind::Fdb)
        .collect();
    assert_eq!(fdb.len(), 1, "{:#?}", direct.links);
    assert!(findings_of(&direct, "fdb_shared_segment").is_empty());

    let hub = x_and_y(true, false);
    assert!(
        hub.links.iter().all(|l| l.kind != LinkKind::Fdb),
        "{:#?}",
        hub.links
    );
    let f = findings_of(&hub, "fdb_shared_segment");
    assert_eq!(f.len(), 1, "{:#?}", hub.findings);
    assert_eq!(f[0].nodes.len(), 2);
    assert!(
        f[0].note.contains("VLAN 10") && f[0].note.contains("000000000b01"),
        "{}",
        f[0].note
    );
}

/// A cable LLDP drew whose two ports' forwarding tables share a host is
/// reported: the neighbour protocol and the tables disagree, so something
/// between them forwards or LLDP leaked. One that agrees is not.
#[test]
fn lldp_and_the_forwarding_tables_disagreeing_is_reported() {
    let agree = x_and_y(false, true);
    assert!(
        agree.links.iter().any(|l| l.kind == LinkKind::Lldp),
        "{:#?}",
        agree.links
    );
    assert!(
        findings_of(&agree, "neighbor_fdb_disagree").is_empty(),
        "{:#?}",
        agree.findings
    );
    let hub = x_and_y(true, true);
    let f = findings_of(&hub, "neighbor_fdb_disagree");
    assert_eq!(f.len(), 1, "{:#?}", hub.findings);
    assert!(
        f[0].note.contains("GigabitEthernet1/0/1")
            && f[0].note.contains("GigabitEthernet1/0/48")
            && f[0].note.contains("VLAN 10"),
        "{}",
        f[0].note
    );
}
