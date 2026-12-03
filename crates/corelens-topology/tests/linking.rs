//! Linking that the field gets wrong: a port spelled the far OS's way,
//! several neighbours on one port, a neighbour that is the device itself,
//! one named by a MAC or with a null management address, CDP heard
//! through a switch that does not speak it, virtual-router MACs, and layer
//! 3 on shared, reused and tunnel subnets. Invented names and
//! documentation addresses only.

use std::collections::BTreeMap;

use corelens_topology::*;

fn row(command: &str, cols: &[(&str, &str)]) -> Row {
    Row { command: command.into(), columns: cols.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), extra: Default::default() }
}

fn device(id: &str, os: &str, tables: Vec<(&str, Vec<Row>)>) -> DeviceIn {
    let mut t: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (name, rows) in tables {
        t.entry(name.to_string()).or_default().extend(rows);
    }
    let n: u8 = id.bytes().map(|b| b % 50).sum::<u8>() % 200 + 1;
    DeviceIn { device_id: id.into(), host: format!("192.0.2.{n}"), os: Some(os.into()), role: Some("switch".into()), prompt: format!("{}#", id.to_uppercase()), version_text: String::new(), tables: t }
}

fn named(id: &str, serial: &str) -> (&'static str, Vec<Row>) {
    ("device", vec![row("show_version", &[("hostname", &id.to_uppercase()), ("serial", serial)])])
}

fn ifaces(names: &[&str]) -> (&'static str, Vec<Row>) {
    ("interface", names.iter().map(|n| row("show_interfaces", &[("name", n)])).collect())
}

fn lldp(local: &str, name: &str, port: &str) -> Row {
    row("show_lldp_neighbors_detail", &[("local_if", local), ("rem_sysname", name), ("rem_port_id", port), ("proto", "lldp")])
}

fn cdp(local: &str, name: &str, port: &str) -> Row {
    row("show_cdp_neighbors_detail", &[("local_if", local), ("rem_sysname", name), ("rem_port_id", port), ("rem_platform", "cisco WS-C2960X-24TS-L"), ("proto", "cdp")])
}

fn node<'a>(g: &'a Graph, name: &str) -> &'a Node {
    g.nodes.iter().find(|n| n.name == name).unwrap_or_else(|| panic!("no node {name}: {:?}", g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()))
}

fn links_between<'a>(g: &'a Graph, a: &str, b: &str) -> Vec<&'a Link> {
    let (a, b) = (node(g, a).id.clone(), node(g, b).id.clone());
    g.links.iter().filter(|l| (l.a.node == a && l.b.node == b) || (l.a.node == b && l.b.node == a)).collect()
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
    for (os, long) in [("hpe_comware", "Ten-GigabitEthernet1/0/49"), ("huawei_vrp", "XGigabitEthernet1/0/49")] {
        let h = device("h1", os, vec![named("h1", "FAKEH0000001"), ifaces(&[long]), ("neighbor", vec![lldp("XGE1/0/49", "C1", "Te1/1/1")])]);
        let c = device("c1", "cisco_ios", vec![named("c1", "FAKEC0000001"), ifaces(&["TenGigabitEthernet1/1/1"]), ("neighbor", vec![lldp("Te1/1/1", "H1", "XGE1/0/49")])]);
        let g = build(&[h, c]);
        let ls = links_between(&g, "H1", "C1");
        assert_eq!(ls.len(), 1, "{os}: one cable: {ls:#?}");
        assert_eq!(port_of(&g, ls[0], "H1").as_deref(), Some(long), "{os}");
        assert_eq!(port_of(&g, ls[0], "C1").as_deref(), Some("TenGigabitEthernet1/1/1"), "{os}");
        assert!(ls[0].both_directions, "{os}: {:#?}", ls[0]);
    }
}

/// netutils' trap: on a Cisco, `PO1/0` is a POS interface and `Po1` a
/// Port-channel. A neighbour naming `PO1/0` is cabled to the POS port.
#[test]
fn a_pos_port_is_not_a_port_channel() {
    let r = device("r1", "cisco_ios", vec![named("r1", "FAKER0000001"), ifaces(&["POS1/0", "Port-channel1"])]);
    let s = device("s1", "cisco_ios", vec![named("s1", "FAKES0000001"), ifaces(&["GigabitEthernet0/1"]), ("neighbor", vec![cdp("Gi0/1", "R1", "PO1/0")])]);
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
    let d1 = device("d1", "cisco_ios", vec![named("d1", "FAKED0000001"), ifaces(&["GigabitEthernet1/0/10"]), ("neighbor", vec![lldp("Gi1/0/10", "A3", "Gi1/0/48"), lldp("Gi1/0/10", "A4", "Gi1/0/48")])]);
    let a3 = device("a3", "cisco_ios", vec![named("a3", "FAKEA0000003"), ifaces(&["GigabitEthernet1/0/48"]), ("neighbor", vec![lldp("Gi1/0/48", "D1", "Gi1/0/10"), lldp("Gi1/0/48", "A4", "Gi1/0/48")])]);
    let a4 = device("a4", "cisco_ios", vec![named("a4", "FAKEA0000004"), ifaces(&["GigabitEthernet1/0/48"]), ("neighbor", vec![lldp("Gi1/0/48", "D1", "Gi1/0/10"), lldp("Gi1/0/48", "A3", "Gi1/0/48")])]);
    let g = build(&[d1, a3, a4]);
    for (a, b) in [("D1", "A3"), ("D1", "A4"), ("A3", "A4")] {
        assert!(links_between(&g, a, b).is_empty(), "{a}–{b} is no cable: {:#?}", g.links);
    }
    let seg: Vec<&Node> = g.nodes.iter().filter(|n| n.kind == NodeKind::UnknownSwitch).collect();
    assert_eq!(seg.len(), 1, "{:#?}", g.nodes);
    let mut ends: Vec<(String, String)> = g.links.iter().filter(|l| l.b.node == seg[0].id || l.a.node == seg[0].id).map(|l| {
        let e = if l.a.node == seg[0].id { &l.b } else { &l.a };
        (g.node(&e.node).unwrap().name.clone(), e.port.clone().unwrap_or_default())
    }).collect();
    ends.sort();
    assert_eq!(ends, vec![("A3".into(), "GigabitEthernet1/0/48".into()), ("A4".into(), "GigabitEthernet1/0/48".into()), ("D1".into(), "GigabitEthernet1/0/10".into())]);
    assert_eq!(finding(&g, "lldp_flooding_suspected").len(), 1, "{:#?}", g.findings);
}

/// One box that CDP finds and LLDP's chassis ID cannot (a placeholder of
/// the same name) is one box heard twice, not two behind a hub.
#[test]
fn one_box_heard_under_one_name_twice_is_no_shared_segment() {
    let s1 = device("s1", "cisco_ios", vec![named("s1", "FAKES0000001"), ifaces(&["GigabitEthernet1/0/1"]), ("neighbor", vec![cdp("Gi1/0/1", "S2", "Gi1/0/2"), row("show_lldp_neighbors_detail", &[("local_if", "Gi1/0/1"), ("rem_sysname", "S2"), ("rem_chassis_id", "0000.5e00.53ee"), ("rem_port_id", "Gi1/0/2"), ("proto", "lldp")])])]);
    let s2 = device("s2", "cisco_ios", vec![("device", vec![row("show_version", &[("hostname", "S2"), ("serial", "FAKES0000002"), ("base_mac", "0000.5e00.5302")])]), ifaces(&["GigabitEthernet1/0/2"])]);
    let g = build(&[s1, s2]);
    assert!(!g.nodes.iter().any(|n| n.kind == NodeKind::UnknownSwitch), "{:#?}", g.nodes);
    assert!(finding(&g, "lldp_flooding_suspected").is_empty() && finding(&g, "cdp_through_switch").is_empty(), "{:#?}", g.findings);
}

/// D1 and A3 are cabled to a switch nobody collected that speaks LLDP and
/// floods CDP. Each hears that switch over LLDP and the other over CDP on
/// the same port: the cables are to the switch, CDP's claim is not one.
#[test]
fn cdp_heard_through_a_switch_that_speaks_only_lldp_is_not_a_cable() {
    let sw = |local: &str, port: &str| row("show_lldp_neighbors_detail", &[("local_if", local), ("rem_sysname", "LLDP-ONLY"), ("rem_chassis_id", "0000.5e00.53aa"), ("rem_port_id", port), ("proto", "lldp")]);
    let d1 = device("d1", "cisco_ios", vec![named("d1", "FAKED0000001"), ifaces(&["GigabitEthernet1/0/1"]), ("neighbor", vec![sw("Gi1/0/1", "1"), cdp("Gi1/0/1", "A3", "Gi1/0/48")])]);
    let a3 = device("a3", "cisco_ios", vec![named("a3", "FAKEA0000003"), ifaces(&["GigabitEthernet1/0/48"]), ("neighbor", vec![sw("Gi1/0/48", "2"), cdp("Gi1/0/48", "D1", "Gi1/0/1")])]);
    let g = build(&[d1, a3]);
    assert!(links_between(&g, "D1", "A3").is_empty(), "{:#?}", g.links);
    assert_eq!(links_between(&g, "D1", "LLDP-ONLY").len(), 1);
    assert_eq!(links_between(&g, "A3", "LLDP-ONLY").len(), 1);
    assert_eq!(finding(&g, "cdp_through_switch").len(), 2, "{:#?}", g.findings);
}

/// CDP and LLDP disagree about the far port of one cable: LLDP's is taken
/// and the disagreement is reported.
#[test]
fn sources_that_disagree_about_a_port_are_reported_and_lldp_wins() {
    let s1 = device("s1", "cisco_ios", vec![named("s1", "FAKES0000001"), ifaces(&["GigabitEthernet1/0/1"]), ("neighbor", vec![cdp("Gi1/0/1", "S2", "Gi1/0/2"), lldp("Gi1/0/1", "S2", "Gi1/0/3")])]);
    let s2 = device("s2", "cisco_ios", vec![named("s2", "FAKES0000002"), ifaces(&["GigabitEthernet1/0/2", "GigabitEthernet1/0/3"])]);
    let g = build(&[s1, s2]);
    let ls = links_between(&g, "S1", "S2");
    assert_eq!(ls.len(), 1, "{ls:#?}");
    assert_eq!(port_of(&g, ls[0], "S2").as_deref(), Some("GigabitEthernet1/0/3"));
    assert_eq!(finding(&g, "sources_disagree").len(), 1, "{:#?}", g.findings);
}

/// Two neighbours nobody collected that advertise 0.0.0.0 and the
/// loopback as their management address are two boxes, known by name and
/// chassis, and neither address is theirs.
#[test]
fn a_null_management_address_names_nobody() {
    let n = |local: &str, name: &str, chassis: &str, ip: &str| row("show_lldp_neighbors_detail", &[("local_if", local), ("rem_sysname", name), ("rem_chassis_id", chassis), ("rem_port_id", "eth0"), ("rem_mgmt_ip", ip), ("proto", "lldp")]);
    let s1 = device("s1", "cisco_ios", vec![named("s1", "FAKES0000001"), ("neighbor", vec![n("Gi1/0/5", "CAM-1", "0000.5e00.5301", "0.0.0.0"), n("Gi1/0/6", "CAM-2", "0000.5e00.5302", "0.0.0.0"), n("Gi1/0/7", "CAM-3", "0000.5e00.5303", "127.0.0.1")])]);
    let g = build(&[s1]);
    for c in ["CAM-1", "CAM-2", "CAM-3"] {
        let cam = node(&g, c);
        assert_eq!(links_between(&g, "S1", c).len(), 1, "{c}");
        assert!(cam.mgmt_ip.is_none() && cam.addresses.is_empty(), "{c}: {cam:#?}");
    }
}

/// A neighbour whose name is a MAC (lldpd with no host name) is the box
/// that has that MAC; one nobody has is no node, and is reported.
#[test]
fn a_neighbour_named_by_a_mac_is_found_by_it_or_dropped() {
    let s1 = device("s1", "cisco_ios", vec![named("s1", "FAKES0000001"), ("neighbor", vec![lldp("Gi1/0/1", "00:00:5e:00:53:21", "Gi1/0/2"), lldp("Gi1/0/9", "00:00:5e:00:53:99", "eth0")])]);
    let s2 = device("s2", "cisco_ios", vec![named("s2", "FAKES0000002"), ("interface", vec![row("show_interfaces", &[("name", "GigabitEthernet1/0/2"), ("mac", "0000.5e00.5321")])])]);
    let g = build(&[s1, s2]);
    assert_eq!(links_between(&g, "S1", "S2").len(), 1, "{:#?}", g.links);
    assert!(!g.nodes.iter().any(|n| n.name.contains(':')), "no node named by a MAC: {:?}", g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>());
    assert_eq!(finding(&g, "neighbor_named_by_mac").len(), 1, "{:#?}", g.findings);
}

/// A switch that hears itself, by its name or by a stack member's MAC,
/// has a loop between two of its own ports: reported, never a link or a
/// placeholder.
#[test]
fn a_device_that_hears_itself_is_reported_not_linked() {
    let member = |m: &str, serial: &str, mac: &str| row("show_switch", &[("member", m), ("serial", serial), ("mac", mac)]);
    let s1 = device("s1", "cisco_ios", vec![
        named("s1", "FAKES0000001"),
        ("ha_pair", vec![member("1", "FAKES0000001", "0000.5e00.5311"), member("2", "FAKES0000011", "0000.5e00.5312")]),
        ("neighbor", vec![lldp("Gi1/0/1", "S1", "Gi1/0/2"), row("show_lldp_neighbors_detail", &[("local_if", "Gi1/0/3"), ("rem_sysname", "s1-member2"), ("rem_chassis_id", "0000.5e00.5312"), ("rem_port_id", "Gi2/0/3"), ("proto", "lldp")])]),
    ]);
    let g = build(&[s1]);
    assert!(g.links.is_empty(), "{:#?}", g.links);
    assert_eq!(g.nodes.len(), 1, "{:?}", g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>());
    assert_eq!(finding(&g, "neighbor_is_self").len(), 2, "{:#?}", g.findings);
}

/// A cable one end reports where the other end runs the same protocol and
/// says nothing of it: unidirectional, reported. A neighbour that was not
/// collected is listed as such.
#[test]
fn one_sided_cables_and_uncollected_neighbours_are_reported() {
    let s1 = device("s1", "cisco_ios", vec![named("s1", "FAKES0000001"), ("neighbor", vec![lldp("Gi1/0/1", "S2", "Gi1/0/2"), lldp("Gi1/0/9", "AP-1", "eth0")])]);
    let s2 = device("s2", "cisco_ios", vec![named("s2", "FAKES0000002"), ifaces(&["GigabitEthernet1/0/2"]), ("neighbor", vec![lldp("Gi1/0/7", "AP-2", "eth0")])]);
    let g = build(&[s1, s2]);
    let u = finding(&g, "unidirectional_link");
    assert_eq!(u.len(), 1, "{:#?}", g.findings);
    assert!(u[0].note.contains("S1") && u[0].note.contains("S2"), "{}", u[0].note);
    let n = finding(&g, "neighbors_not_collected");
    assert_eq!(n.len(), 1, "{:#?}", g.findings);
    assert!(n[0].note.contains("AP-1") && n[0].note.contains("AP-2"), "{}", n[0].note);
}

/// One address on two boxes' physical ports, one MAC on two boxes'
/// physical ports: duplicates, reported.
#[test]
fn duplicate_addresses_and_macs_are_reported() {
    let box_ = |id: &str, serial: &str| {
        device(id, "cisco_ios", vec![
            named(id, serial),
            ("interface", vec![row("show_interfaces", &[("name", "GigabitEthernet0/1"), ("mac", "0000.5e00.5340")])]),
            ("ip_address", vec![row("show_ip_interface_brief", &[("interface", "GigabitEthernet0/1"), ("ip", "198.51.100.40"), ("prefixlen", "24")])]),
        ])
    };
    let g = build(&[box_("r1", "FAKER0000001"), box_("r2", "FAKER0000002")]);
    assert_eq!(finding(&g, "duplicate_address").len(), 1, "{:#?}", g.findings);
    assert_eq!(finding(&g, "duplicate_mac").len(), 1, "{:#?}", g.findings);
}

/// HSRP's, VRRP's and GLBP's virtual MACs are a role, not a box: never
/// an endpoint, never placed.
#[test]
fn a_virtual_router_mac_is_no_endpoint() {
    let mt = |mac: &str, port: &str| row("show_mac_address_table", &[("vlan", "10"), ("mac", mac), ("interface", port), ("type", "DYNAMIC")]);
    let s1 = device("s1", "cisco_ios", vec![
        named("s1", "FAKES0000001"),
        ("mac_table", vec![mt("0000.0c07.ac0a", "Gi1/0/1"), mt("0000.0c9f.f00a", "Gi1/0/2"), mt("0000.5e00.010a", "Gi1/0/3"), mt("0007.b400.0a01", "Gi1/0/4"), mt("0000.5e00.5355", "Gi1/0/5")]),
        ("arp", vec![row("show_ip_arp", &[("ip", "198.51.100.1"), ("mac", "0000.0c07.ac0a"), ("interface", "Vlan10")])]),
    ]);
    let g = build(&[s1]);
    let macs: Vec<&str> = g.endpoints.iter().map(|e| e.mac.as_str()).collect();
    assert_eq!(macs, vec!["00005e005355"], "only the host is an endpoint: {:#?}", g.endpoints);
}

// ------------------------------------------------------------- layer 3

fn router(id: &str, addrs: &[(&str, &str, &str, &str)]) -> DeviceIn {
    device(id, "cisco_ios", vec![named(id, &format!("FAKE{}0000", id.to_uppercase())), ("ip_address", addrs.iter().map(|(i, ip, len, vrf)| row("show_ip_interface_brief", &[("interface", i), ("ip", ip), ("prefixlen", len), ("vrf", vrf)])).collect())])
}

/// Five routers on one /24 are one segment with five members, not ten
/// adjacencies; two on a /30 are one adjacency.
#[test]
fn a_subnet_with_many_routers_is_a_segment_not_a_mesh() {
    let mut rs: Vec<DeviceIn> = (1..=5).map(|i| router(&format!("r{i}"), &[("GigabitEthernet0/0", &format!("192.0.2.{i}"), "24", "")])).collect();
    rs[0].tables.get_mut("ip_address").unwrap().push(row("show_ip_interface_brief", &[("interface", "GigabitEthernet0/1"), ("ip", "198.51.100.1"), ("prefixlen", "30")]));
    rs[1].tables.get_mut("ip_address").unwrap().push(row("show_ip_interface_brief", &[("interface", "GigabitEthernet0/1"), ("ip", "198.51.100.2"), ("prefixlen", "30")]));
    let g = build(&rs);
    assert!(g.l3.iter().all(|a| a.subnet != "192.0.2.0/24"), "{:#?}", g.l3);
    let seg: Vec<&L3Segment> = g.l3_segments.iter().filter(|s| s.subnet == "192.0.2.0/24").collect();
    assert_eq!(seg.len(), 1, "{:#?}", g.l3_segments);
    assert_eq!(seg[0].members.len(), 5);
    assert_eq!(g.l3.iter().filter(|a| a.subnet == "198.51.100.0/30").count(), 1);
}

/// An address two routers both own (an FHRP virtual address, anycast)
/// joins neither to the other; a tunnel's subnet is an overlay, not a LAN.
#[test]
fn shared_addresses_and_tunnels_are_no_adjacency() {
    let r1 = router("r1", &[("Vlan10", "192.0.2.254", "24", ""), ("Tunnel0", "10.9.0.1", "24", "")]);
    let r2 = router("r2", &[("Vlan10", "192.0.2.254", "24", ""), ("Tunnel0", "10.9.0.2", "24", "")]);
    let g = build(&[r1, r2]);
    assert!(g.l3.is_empty() && g.l3_segments.is_empty(), "{:#?} {:#?}", g.l3, g.l3_segments);
}

/// One /30 in two VRFs is two links; the same /30 on four routers in one
/// table is address space used twice, and only the pair a cable joins is
/// an adjacency.
#[test]
fn a_slash_30_used_twice_is_scoped_by_vrf_or_by_its_cable() {
    let g = build(&[router("r1", &[("Gi0/0", "10.0.0.1", "30", "A")]), router("r2", &[("Gi0/0", "10.0.0.2", "30", "A")]), router("r3", &[("Gi0/0", "10.0.0.1", "30", "B")]), router("r4", &[("Gi0/0", "10.0.0.2", "30", "B")])]);
    let pairs: Vec<(String, String)> = g.l3.iter().map(|a| (g.node(&a.a).unwrap().name.clone(), g.node(&a.b).unwrap().name.clone())).collect();
    assert_eq!(pairs.len(), 2, "{pairs:?}");
    assert!(pairs.iter().all(|(a, b)| (a, b) == (&"R1".to_string(), &"R2".to_string()) || (a, b) == (&"R3".to_string(), &"R4".to_string())), "{pairs:?}");
    // The same four in one table, R1 cabled to R2 only.
    let mut rs = vec![router("r1", &[("GigabitEthernet0/0", "10.0.0.1", "30", "")]), router("r2", &[("GigabitEthernet0/0", "10.0.0.2", "30", "")]), router("r3", &[("GigabitEthernet0/0", "10.0.0.1", "30", "")]), router("r4", &[("GigabitEthernet0/0", "10.0.0.2", "30", "")])];
    rs[0].tables.insert("neighbor".into(), vec![cdp("Gi0/0", "R2", "Gi0/0")]);
    let g = build(&rs);
    let pairs: Vec<(String, String)> = g.l3.iter().map(|a| (g.node(&a.a).unwrap().name.clone(), g.node(&a.b).unwrap().name.clone())).collect();
    assert_eq!(pairs, vec![("R1".to_string(), "R2".to_string())]);
    assert_eq!(finding(&g, "address_space_reused").len(), 1, "{:#?}", g.findings);
}

/// A shared subnet whose far address is in the near router's ARP table is
/// confirmed by it.
#[test]
fn arp_confirms_a_shared_subnet() {
    let mut r1 = router("r1", &[("GigabitEthernet0/0", "10.0.0.1", "31", "")]);
    r1.tables.insert("arp".into(), vec![row("show_ip_arp", &[("ip", "10.0.0.0"), ("mac", "0000.5e00.5377"), ("interface", "GigabitEthernet0/0")])]);
    let r2 = router("r2", &[("GigabitEthernet0/0", "10.0.0.0", "31", "")]);
    let g = build(&[r1, r2]);
    assert_eq!(g.l3.len(), 1);
    assert_eq!(g.l3[0].confirmed_by, vec!["arp"]);
    assert!(g.l3[0].confidence > 0.4);
}

fn ospf(neighbor_ip: &str, neighbor_id: Option<&str>) -> Row {
    let mut cols = vec![("neighbor_ip", neighbor_ip), ("state", "FULL/ -"), ("proto", "ospf")];
    if let Some(id) = neighbor_id {
        cols.push(("neighbor_id", id));
    }
    row("show_ip_ospf_neighbor", &cols)
}

fn l3_pairs(g: &Graph) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = g
        .l3
        .iter()
        .map(|a| {
            let (x, y) = (g.node(&a.a).unwrap().name.clone(), g.node(&a.b).unwrap().name.clone());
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
        router("r4", &[("GigabitEthernet0/0", "10.0.0.2", "30", ""), ("Loopback0", "198.51.100.4", "32", "")]),
    ];
    rs[0].tables.insert("neighbor".into(), vec![cdp("Gi0/0", "R2", "Gi0/0")]);
    rs[2].tables.insert("routing_neighbor".into(), vec![ospf("10.0.0.2", Some("198.51.100.4"))]);
    rs[3].tables.insert("routing_neighbor".into(), vec![ospf("10.0.0.1", None)]);
    let g = build(&rs);
    assert_eq!(l3_pairs(&g), vec![("R1".to_string(), "R2".to_string()), ("R3".to_string(), "R4".to_string())], "{:#?}", g.l3);
    let r34 = g.l3.iter().find(|a| [&a.a, &a.b].iter().any(|n| g.node(n).unwrap().name == "R3")).unwrap();
    assert_eq!(r34.confirmed_by, vec!["ospf"]);
}

/// A VRRP address owner's virtual address is its own interface address:
/// still its address on that subnet. A virtual address elsewhere, in
/// another table, takes nothing from a box that owns the same address.
#[test]
fn a_virtual_address_that_is_the_owner_s_own_still_joins_it() {
    let vrrp = |vip: &str| ("fhrp", vec![row("show_vrrp", &[("interface", "Vlan10"), ("group", "10"), ("vip", vip), ("proto", "vrrp")])]);
    let mut r1 = router("r1", &[("Vlan10", "10.0.0.1", "29", "")]);
    r1.tables.extend([vrrp("10.0.0.1")].map(|(k, v)| (k.to_string(), v)));
    let mut r2 = router("r2", &[("Vlan10", "10.0.0.2", "29", "")]);
    r2.tables.extend([vrrp("10.0.0.1")].map(|(k, v)| (k.to_string(), v)));
    r2.tables.insert("routing_neighbor".into(), vec![ospf("10.0.0.1", None)]);
    let g = build(&[r1, r2]);
    assert_eq!(l3_pairs(&g), vec![("R1".to_string(), "R2".to_string())], "{:#?}", g.l3);
    assert_eq!(g.l3[0].confidence, 1.0);

    let r5 = router("r5", &[("GigabitEthernet0/0", "10.1.1.1", "30", "X")]);
    let r6 = router("r6", &[("GigabitEthernet0/0", "10.1.1.2", "30", "X")]);
    let mut r7 = router("r7", &[("Vlan20", "10.1.1.2", "24", "")]);
    r7.tables.extend([vrrp("10.1.1.1")].map(|(k, v)| (k.to_string(), v)));
    let g = build(&[r5, r6, r7]);
    assert_eq!(l3_pairs(&g), vec![("R5".to_string(), "R6".to_string())], "{:#?}", g.l3);
}

/// The two members of a firewall HA pair, collected one by one, answer
/// with the same interface addresses: together they are one box on each
/// subnet, joined to the router beside them, never address space used
/// twice and never an adjacency to each other.
#[test]
fn an_ha_pair_s_shared_addresses_keep_it_on_its_subnets() {
    let ha = || ("ha_pair", vec![row("get_system_ha_status", &[("serial", "FAKEFGT0000001"), ("role", "primary")]), row("get_system_ha_status", &[("serial", "FAKEFGT0000002"), ("role", "secondary")])]);
    let addrs = || ("ip_address", vec![row("get_system_interface", &[("interface", "internal1"), ("ip", "10.40.10.1"), ("prefixlen", "24")]), row("get_system_interface", &[("interface", "wan1"), ("ip", "198.51.100.1"), ("prefixlen", "30")])]);
    let f1 = device("fgt1", "fortios", vec![named("fgt1", "FAKEFGT0000001"), ha(), addrs()]);
    let f2 = device("fgt2", "fortios", vec![named("fgt2", "FAKEFGT0000002"), ha(), addrs()]);
    let rtr = router("rtr", &[("GigabitEthernet0/0/1", "10.40.10.254", "24", "")]);
    let isp = router("isp", &[("GigabitEthernet0/0/0", "198.51.100.2", "30", "")]);
    let g = build(&[f1, f2, rtr, isp]);
    let want: Vec<(String, String)> = [("FGT1", "ISP"), ("FGT1", "RTR"), ("FGT2", "ISP"), ("FGT2", "RTR")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    assert_eq!(l3_pairs(&g), want, "{:#?}", g.l3);
    assert!(finding(&g, "address_space_reused").is_empty(), "{:#?}", g.findings);
}
