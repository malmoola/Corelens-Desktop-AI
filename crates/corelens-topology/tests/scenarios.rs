//! Small networks with the graph each must give, written out by hand.
//! Rows are what `collection_db::read_table` returns — the spec's
//! columns and the command they came from. Invented names and documentation
//! addresses only.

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

fn device(id: &str, host: &str, os: &str, role: &str, tables: Vec<(&str, Vec<Row>)>) -> DeviceIn {
    let mut t: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (name, rows) in tables {
        t.entry(name.to_string()).or_default().extend(rows);
    }
    DeviceIn {
        device_id: id.into(),
        host: host.into(),
        os: Some(os.into()),
        role: Some(role.into()),
        prompt: format!("{}#", id.to_uppercase()),
        version_text: String::new(),
        tables: t,
    }
}

fn cdp(local: &str, name: &str, port: &str, ip: &str) -> Row {
    row(
        "show_cdp_neighbors_detail",
        &[
            ("local_if", local),
            ("rem_sysname", name),
            ("rem_port_id", port),
            ("rem_mgmt_ip", ip),
            ("rem_platform", "cisco WS-C2960X-24TS-L"),
            ("proto", "cdp"),
        ],
    )
}

/// Two Catalysts cabled twice: one plain link seen from both ends, and a
/// two-member LACP bundle both ends list. SW2 was collected on two addresses.
fn two_switches() -> Vec<DeviceIn> {
    let sw1 = device(
        "sw1",
        "192.0.2.1",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[
                        ("hostname", "SW1"),
                        ("serial", "FAKE0000001"),
                        ("model", "WS-C2960X-48TS-L"),
                    ],
                )],
            ),
            (
                "interface",
                vec![row(
                    "show_interfaces",
                    &[("name", "Vlan10"), ("mac", "0000.0000.0101")],
                )],
            ),
            (
                "ip_address",
                vec![row(
                    "show_ip_interface_brief",
                    &[
                        ("interface", "Vlan10"),
                        ("ip", "192.0.2.1"),
                        ("prefixlen", "24"),
                    ],
                )],
            ),
            (
                "neighbor",
                vec![
                    cdp(
                        "GigabitEthernet1/0/1",
                        "SW2.lab.example.net",
                        "GigabitEthernet1/0/2",
                        "192.0.2.2",
                    ),
                    cdp("Gi1/0/23", "SW2.lab.example.net", "Gi1/0/23", "192.0.2.2"),
                    cdp("Gi1/0/24", "SW2.lab.example.net", "Gi1/0/24", "192.0.2.2"),
                ],
            ),
            (
                "lag",
                vec![row(
                    "show_etherchannel_summary",
                    &[
                        ("name", "Po1"),
                        ("proto", "LACP"),
                        ("members", "Gi1/0/23(P), Gi1/0/24(P)"),
                    ],
                )],
            ),
            (
                "ha_pair",
                vec![
                    row(
                        "show_switch",
                        &[
                            ("member", "1"),
                            ("role", "active"),
                            ("model", "WS-C2960X-48TS-L"),
                            ("serial", "FAKE0000001"),
                            ("mac", "0000.0000.0100"),
                        ],
                    ),
                    row(
                        "show_switch",
                        &[
                            ("member", "2"),
                            ("role", "standby"),
                            ("model", "WS-C2960X-48TS-L"),
                            ("serial", "FAKE0000011"),
                            ("mac", "0000.0000.0110"),
                        ],
                    ),
                ],
            ),
            (
                "mac_table",
                vec![
                    row(
                        "show_mac_address_table",
                        &[
                            ("vlan", "10"),
                            ("mac", "0000.0000.0901"),
                            ("interface", "Gi1/0/7"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                    // The ASA's MAC, learned in transit over the bundle: not where it lives.
                    row(
                        "show_mac_address_table",
                        &[
                            ("vlan", "10"),
                            ("mac", "0000.0000.0301"),
                            ("interface", "Po1"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                    row(
                        "show_mac_address_table",
                        &[
                            ("vlan", "1"),
                            ("mac", "0000.0000.0101"),
                            ("interface", "CPU"),
                            ("type", "STATIC"),
                        ],
                    ),
                ],
            ),
            (
                "arp",
                vec![row(
                    "show_ip_arp",
                    &[
                        ("ip", "192.0.2.77"),
                        ("mac", "0000.0000.0901"),
                        ("interface", "Vlan10"),
                    ],
                )],
            ),
            (
                "routing_neighbor",
                vec![row(
                    "show_ip_ospf_neighbor",
                    &[
                        ("neighbor_id", "198.51.100.2"),
                        ("neighbor_ip", "198.51.100.2"),
                        ("state", "FULL/DR"),
                        ("proto", "ospf"),
                    ],
                )],
            ),
        ],
    );
    let sw2_rows = |id: &str, host: &str| {
        device(
            id,
            host,
            "cisco_ios",
            "switch",
            vec![
                (
                    "device",
                    vec![row(
                        "show_version",
                        &[("hostname", "SW2"), ("serial", "FAKE0000002")],
                    )],
                ),
                (
                    "interface",
                    vec![row(
                        "show_interfaces",
                        &[("name", "Vlan10"), ("mac", "0000.0000.0201")],
                    )],
                ),
                (
                    "ip_address",
                    vec![
                        row(
                            "show_ip_interface_brief",
                            &[
                                ("interface", "Vlan10"),
                                ("ip", "192.0.2.2"),
                                ("prefixlen", "24"),
                            ],
                        ),
                        row(
                            "show_ip_interface_brief",
                            &[
                                ("interface", "Gi1/0/48"),
                                ("ip", "198.51.100.2"),
                                ("prefixlen", "30"),
                            ],
                        ),
                    ],
                ),
                (
                    "neighbor",
                    vec![
                        cdp("Gi1/0/2", "SW1", "Gi1/0/1", "192.0.2.1"),
                        cdp("Gi1/0/23", "SW1", "Gi1/0/23", "192.0.2.1"),
                        cdp("Gi1/0/24", "SW1", "Gi1/0/24", "192.0.2.1"),
                        row(
                            "show_lldp_neighbors_detail",
                            &[
                                ("local_if", "Gi1/0/30"),
                                ("rem_sysname", "AP-FLOOR2"),
                                ("rem_chassis_id", "0000.0000.0a01"),
                                ("rem_port_id", "eth0"),
                                ("rem_caps", "B, W"),
                                ("proto", "lldp"),
                            ],
                        ),
                    ],
                ),
                (
                    "lag",
                    vec![row(
                        "show_etherchannel_summary",
                        &[("name", "Po1"), ("members", "Gi1/0/23(P) Gi1/0/24(P)")],
                    )],
                ),
                (
                    "mac_table",
                    vec![
                        row(
                            "show_mac_address_table",
                            &[
                                ("vlan", "10"),
                                ("mac", "0000.0000.0301"),
                                ("interface", "Gi1/0/5"),
                                ("type", "DYNAMIC"),
                            ],
                        ),
                        row(
                            "show_mac_address_table",
                            &[
                                ("vlan", "20"),
                                ("mac", "0000.0000.0801"),
                                ("interface", "Gi1/0/10"),
                                ("type", "DYNAMIC"),
                            ],
                        ),
                        row(
                            "show_mac_address_table",
                            &[
                                ("vlan", "20"),
                                ("mac", "0000.0000.0802"),
                                ("interface", "Gi1/0/10"),
                                ("type", "DYNAMIC"),
                            ],
                        ),
                        row(
                            "show_mac_address_table",
                            &[
                                ("vlan", "20"),
                                ("mac", "0000.0000.0803"),
                                ("interface", "Gi1/0/10"),
                                ("type", "DYNAMIC"),
                            ],
                        ),
                        row(
                            "show_mac_address_table",
                            &[
                                ("vlan", "20"),
                                ("mac", "0000.0000.0804"),
                                ("interface", "Gi1/0/10"),
                                ("type", "DYNAMIC"),
                            ],
                        ),
                    ],
                ),
            ],
        )
    };
    let asa = device(
        "fw1",
        "192.0.2.254",
        "cisco_asa",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "FW1"), ("serial", "FAKE0000003")],
                )],
            ),
            (
                "interface",
                vec![row(
                    "show_interface",
                    &[("name", "GigabitEthernet0/1"), ("mac", "0000.0000.0301")],
                )],
            ),
            (
                "ip_address",
                vec![row(
                    "show_interface_ip_brief",
                    &[
                        ("interface", "inside"),
                        ("ip", "192.0.2.254"),
                        ("prefixlen", "255.255.255.0"),
                    ],
                )],
            ),
        ],
    );
    vec![
        sw1,
        sw2_rows("sw2", "192.0.2.2"),
        sw2_rows("sw2-again", "198.51.100.2"),
        asa,
    ]
}

fn node_named<'a>(g: &'a Graph, name: &str) -> &'a Node {
    g.nodes.iter().find(|n| n.name == name).unwrap_or_else(|| {
        panic!(
            "no node {name}: {:?}",
            g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
        )
    })
}

#[test]
fn one_box_reached_on_two_addresses_is_one_node() {
    let g = build(&two_switches());
    let sw2: Vec<&Node> = g.nodes.iter().filter(|n| n.name == "SW2").collect();
    assert_eq!(sw2.len(), 1, "SW2 twice");
    assert_eq!(sw2[0].device_ids, vec!["sw2", "sw2-again"]);
    assert_eq!(
        g.nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Collected)
            .count(),
        3
    );
}

/// One MAC on two devices is not one device. Two firewall clusters left
/// at the same HA group draw the same virtual MACs, and two hosts with the
/// same virtual-router address do too: the second was folded into the
/// first by that MAC alone, although each had read a serial and the two
/// serials named different chassis. One node then held both, the second
/// was never drawn, and a path was decided on a mixture of the two.
#[test]
fn two_boxes_that_share_a_mac_and_name_different_chassis_are_two_nodes() {
    let fw = |id: &str, host: &str, name: &str, serial: &str| {
        device(
            id,
            host,
            "fortinet",
            "firewall",
            vec![
                (
                    "device",
                    vec![row(
                        "get_system_status",
                        &[("hostname", name), ("serial", serial)],
                    )],
                ),
                (
                    "interface",
                    vec![
                        row(
                            "interface",
                            &[("name", "port1"), ("mac", "00:09:0f:09:00:00")],
                        ),
                        row(
                            "interface",
                            &[("name", "port2"), ("mac", "00:09:0f:09:00:01")],
                        ),
                    ],
                ),
            ],
        )
    };
    let g = build(&[
        fw("hq", "192.0.2.1", "HQ-FW", "FGTFAKE0000001"),
        fw("br", "198.51.100.1", "BR-FW", "FGTFAKE0000002"),
    ]);
    let collected: Vec<&Node> = g
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Collected)
        .collect();
    assert_eq!(
        collected.len(),
        2,
        "{:?}",
        collected
            .iter()
            .map(|n| (&n.name, &n.device_ids))
            .collect::<Vec<_>>()
    );
    for n in &collected {
        assert_eq!(
            (n.device_ids.len(), n.serials.len()),
            (1, 1),
            "{} holds {:?} {:?}",
            n.name,
            n.device_ids,
            n.serials
        );
    }
    // The same box seen twice with no serial read the second time is still
    // one. It shows the prompt it showed the first time: its own name.
    let again = DeviceIn {
        prompt: "HQ-FW # ".into(),
        ..device(
            "hq-again",
            "192.0.2.9",
            "fortinet",
            "firewall",
            vec![(
                "interface",
                vec![row(
                    "interface",
                    &[("name", "port1"), ("mac", "00:09:0f:0a:00:00")],
                )],
            )],
        )
    };
    let first = device(
        "hq1",
        "192.0.2.1",
        "fortinet",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "get_system_status",
                    &[("hostname", "HQ-FW"), ("serial", "FGTFAKE0000001")],
                )],
            ),
            (
                "interface",
                vec![row(
                    "interface",
                    &[("name", "port1"), ("mac", "00:09:0f:0a:00:00")],
                )],
            ),
        ],
    );
    let g = build(&[first, again]);
    assert_eq!(
        g.nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Collected)
            .count(),
        1,
        "a MAC still joins two readings where no serial says otherwise"
    );
}

#[test]
fn a_cable_claimed_from_both_ends_is_one_link_at_full_confidence_with_both_rows() {
    let g = build(&two_switches());
    let (sw1, sw2) = (
        node_named(&g, "SW1").id.clone(),
        node_named(&g, "SW2").id.clone(),
    );
    let plain: Vec<&Link> = g
        .links
        .iter()
        .filter(|l| {
            l.bundle.is_none()
                && [&l.a.node, &l.b.node].contains(&&sw1)
                && [&l.a.node, &l.b.node].contains(&&sw2)
        })
        .collect();
    assert_eq!(plain.len(), 1, "{plain:?}");
    let l = plain[0];
    assert!(l.both_directions);
    assert_eq!(l.confidence, 1.0);
    // Two collections of SW2 each said so, and SW1 said so: three rows.
    assert!(l.evidence.len() >= 2, "{:?}", l.evidence);
    let ports: Vec<Option<String>> = vec![l.a.port.clone(), l.b.port.clone()];
    assert!(
        ports.contains(&Some("GigabitEthernet1/0/1".into()))
            && ports.contains(&Some("GigabitEthernet1/0/2".into())),
        "{ports:?}"
    );
}

#[test]
fn a_bundle_listed_at_both_ends_is_one_logical_link_with_its_members() {
    let g = build(&two_switches());
    let bundles: Vec<&Link> = g.links.iter().filter(|l| l.bundle.is_some()).collect();
    assert_eq!(bundles.len(), 1, "{bundles:?}");
    let b = bundles[0].bundle.as_ref().unwrap();
    assert_eq!(b.members.len(), 2);
    assert_eq!(b.a_name.as_deref(), Some("Port-channel1"));
    assert_eq!(b.b_name.as_deref(), Some("Port-channel1"));
    assert!(bundles[0].both_directions && bundles[0].confidence == 1.0);
    assert!(
        !g.findings.iter().any(|f| f.kind.starts_with("bundle")),
        "{:?}",
        g.findings
    );
}

#[test]
fn a_stack_is_one_node_with_its_members() {
    let g = build(&two_switches());
    let sw1 = node_named(&g, "SW1");
    assert_eq!(sw1.stack_kind.as_deref(), Some("stack"));
    assert_eq!(
        sw1.members
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        vec!["1", "2"]
    );
    assert!(
        sw1.serials.contains("FAKE0000011"),
        "the second member's serial identifies the stack too"
    );
}

#[test]
fn a_device_without_lldp_is_placed_where_its_mac_is_learned_not_where_it_transits() {
    let g = build(&two_switches());
    let (sw2, fw) = (
        node_named(&g, "SW2").id.clone(),
        node_named(&g, "FW1").id.clone(),
    );
    let inferred: Vec<&Link> = g
        .links
        .iter()
        .filter(|l| l.kind == LinkKind::InferredMac && l.b.node == fw)
        .collect();
    assert_eq!(inferred.len(), 1, "{inferred:?}");
    let l = inferred[0];
    assert_eq!(
        l.a.node, sw2,
        "placed on SW2 (one MAC on the port), not on SW1's bundle"
    );
    assert_eq!(l.a.port.as_deref(), Some("GigabitEthernet1/0/5"));
    assert_eq!(l.confidence, 0.6);
    assert!(
        l.evidence[0].note.contains("0000") && l.evidence[0].note.contains("no CDP/LLDP"),
        "{:?}",
        l.evidence
    );
}

#[test]
fn a_crowd_is_an_unknown_switch_and_a_lone_stranger_an_endpoint_with_its_address() {
    let g = build(&two_switches());
    let unknown: Vec<&Node> = g
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::UnknownSwitch)
        .collect();
    assert_eq!(unknown.len(), 1);
    assert!(
        unknown[0].name.contains("GigabitEthernet1/0/10"),
        "{}",
        unknown[0].name
    );
    let e = g
        .endpoints
        .iter()
        .find(|e| e.mac == "000000000901")
        .expect("the endpoint on SW1 Gi1/0/7");
    assert_eq!(
        e.port, "GigabitEthernet1/0/7",
        "the graph keeps the long form; the view shortens it"
    );
    assert_eq!(e.ip.as_deref(), Some("192.0.2.77"));
    assert_eq!(
        g.endpoints
            .iter()
            .filter(|e| e.port.ends_with("1/0/10"))
            .count(),
        4,
        "the crowd is kept for the page to hang off the unknown switch"
    );
}

#[test]
fn a_neighbour_nobody_collected_is_a_placeholder_seen_from_one_end() {
    let g = build(&two_switches());
    let ap = node_named(&g, "AP-FLOOR2");
    assert_eq!(ap.kind, NodeKind::Neighbor);
    let l = g
        .links
        .iter()
        .find(|l| l.b.node == ap.id || l.a.node == ap.id)
        .unwrap();
    assert_eq!(l.confidence, 0.7);
    assert!(!l.both_directions);
    assert_eq!(l.kind, LinkKind::Lldp);
}

#[test]
fn shared_subnets_are_layer_three_and_a_routing_neighbour_confirms_one() {
    let g = build(&two_switches());
    let (sw1, sw2, fw) = (
        node_named(&g, "SW1").id.clone(),
        node_named(&g, "SW2").id.clone(),
        node_named(&g, "FW1").id.clone(),
    );
    // Three routers on one /24 are one segment, not every pair of them;
    // the pair a routing protocol joins is an adjacency as well.
    let seg: Vec<&L3Segment> = g
        .l3_segments
        .iter()
        .filter(|s| s.subnet == "192.0.2.0/24")
        .collect();
    assert_eq!(seg.len(), 1, "{:?}", g.l3_segments);
    let on: std::collections::BTreeSet<&String> = seg[0].members.iter().map(|m| &m.node).collect();
    assert_eq!(on, [&sw1, &sw2, &fw].into_iter().collect());
    let vlan10: Vec<&L3Adjacency> = g.l3.iter().filter(|a| a.subnet == "192.0.2.0/24").collect();
    assert_eq!(vlan10.len(), 1, "only the routed pair — {vlan10:?}");
    let sw1_sw2 = vlan10[0];
    assert!(
        [&sw1_sw2.a, &sw1_sw2.b].contains(&&sw1) && [&sw1_sw2.a, &sw1_sw2.b].contains(&&sw2),
        "{sw1_sw2:?}"
    );
    assert_eq!(sw1_sw2.confirmed_by, vec!["ospf"]);
    assert_eq!(sw1_sw2.confidence, 1.0);
    assert!(
        !vlan10.iter().any(|a| [&a.a, &a.b].contains(&&fw)),
        "the subnet alone joins FW1 to the segment, not to each router"
    );
}

#[test]
fn a_bundle_whose_members_reach_two_boxes_is_a_finding() {
    let mut devs = two_switches();
    // One member of SW1's Po1 now lands on a third switch.
    let sw1 = &mut devs[0];
    let n = sw1.tables.get_mut("neighbor").unwrap();
    n[2] = cdp("Gi1/0/24", "SW3", "Gi1/0/1", "192.0.2.3");
    let g = build(&devs);
    assert!(
        g.findings
            .iter()
            .any(|f| f.kind == "bundle_spans_devices" && f.note.contains("Port-channel1")),
        "{:?}",
        g.findings
    );
}

#[test]
fn the_crawl_view_is_what_the_review_screen_reads() {
    let g = build(&two_switches());
    let v = crawl_view::view(&g);
    assert_eq!(v.devices.len(), 3);
    let sw1 = v.devices.iter().find(|d| d.hostname == "SW1").unwrap();
    // Bundle members each as a neighbour, the bundle in port_channels — how the page folds a LAG.
    assert_eq!(sw1.port_channels.len(), 1);
    assert_eq!(sw1.port_channels[0].name, "Po1");
    assert_eq!(sw1.port_channels[0].members, vec!["Gi1/0/23", "Gi1/0/24"]);
    assert_eq!(
        sw1.neighbors
            .iter()
            .filter(|n| n.short_name == "SW2")
            .count(),
        3
    );
    assert!(sw1
        .stack
        .as_ref()
        .map(|s| s.members.len() == 2)
        .unwrap_or(false));
    // The endpoint on Gi1/0/7 is attached, with its address.
    assert!(sw1
        .attached
        .iter()
        .any(|a| a.port == "Gi1/0/7" && a.address.as_deref() == Some("192.0.2.77")));
    let sw2 = v.devices.iter().find(|d| d.hostname == "SW2").unwrap();
    // The firewall placed by MAC is attached on SW2 Gi1/0/5 under its own name.
    assert!(
        sw2.attached
            .iter()
            .any(|a| a.port == "Gi1/0/5" && a.hostname.as_deref() == Some("FW1")),
        "{:?}",
        sw2.attached
    );
    // The crowd on Gi1/0/10: four attached entries with a population of four.
    assert_eq!(
        sw2.attached
            .iter()
            .filter(|a| a.port == "Gi1/0/10" && a.port_population == 4)
            .count(),
        4
    );
    assert_eq!(
        v.not_visited
            .iter()
            .map(|n| n.short_name.as_str())
            .collect::<Vec<_>>(),
        vec!["AP-FLOOR2"]
    );
    // Serialises in the crawl's own camelCase shape.
    let json = serde_json::to_value(sw1).unwrap();
    assert!(
        json.get("portChannels").is_some()
            && json.get("probeTarget").is_some()
            && json.get("reachedBy").is_some()
    );
}

#[test]
fn the_review_toggles_shape_what_the_page_gets() {
    use crawl_view::{view_with, ViewOptions};
    let g = build(&two_switches());
    let sw = |v: &crawl_view::CrawlView, name: &str| {
        v.devices
            .iter()
            .find(|d| d.hostname == name)
            .unwrap()
            .clone()
    };
    let open = view_with(
        &g,
        &ViewOptions {
            collapse_bundles: false,
            ..Default::default()
        },
    );
    assert!(
        sw(&open, "SW1").port_channels.is_empty(),
        "bundles not folded"
    );
    let unstacked = view_with(
        &g,
        &ViewOptions {
            collapse_stacks: false,
            ..Default::default()
        },
    );
    assert!(sw(&unstacked, "SW1").stack.is_none());
    let seen_only = view_with(
        &g,
        &ViewOptions {
            min_confidence: 1.0,
            ..Default::default()
        },
    );
    assert!(
        sw(&seen_only, "SW2")
            .neighbors
            .iter()
            .all(|n| n.short_name != "AP-FLOOR2"),
        "the one-ended link is below 1.0"
    );
    assert!(
        sw(&seen_only, "SW2").attached.is_empty(),
        "nothing placed by MAC at 1.0"
    );
    let no_placeholders = view_with(
        &g,
        &ViewOptions {
            placeholders: false,
            ..Default::default()
        },
    );
    assert!(no_placeholders.not_visited.is_empty());
    assert!(
        sw(&no_placeholders, "SW2")
            .attached
            .iter()
            .all(|a| a.port != "Gi1/0/10"),
        "the crowd goes with the placeholders"
    );
    let vlan20 = view_with(
        &g,
        &ViewOptions {
            vlan: Some("20".into()),
            ..Default::default()
        },
    );
    assert!(sw(&vlan20, "SW1")
        .attached
        .iter()
        .all(|a| a.vlan.as_deref() == Some("20")));
}

/// Two runs of the same network, the second changed. SW1 was
/// renamed and reached on another address, and is still SW1; a cable went,
/// an OSPF neighbour dropped, a route arrived, the firewall was not reached
/// and a new switch was.
#[test]
fn two_runs_differ_in_devices_links_neighbours_peers_and_routes() {
    let before = two_switches();
    let mut after = two_switches();
    {
        let sw1 = after.iter_mut().find(|d| d.device_id == "sw1").unwrap();
        sw1.host = "192.0.2.100".into();
        sw1.tables.get_mut("device").unwrap()[0]
            .columns
            .insert("hostname".into(), "SW1-CORE".into());
        sw1.tables
            .get_mut("neighbor")
            .unwrap()
            .retain(|r| r.get("local_if") != Some("GigabitEthernet1/0/1"));
        sw1.tables.get_mut("routing_neighbor").unwrap()[0]
            .columns
            .insert("state".into(), "INIT/DROTHER".into());
        sw1.tables.entry("route".into()).or_default().push(row(
            "show_ip_route",
            &[
                ("prefix", "203.0.113.0"),
                ("mask", "24"),
                ("proto", "S"),
                ("next_hop", "198.51.100.9"),
            ],
        ));
    }
    for d in after.iter_mut().filter(|d| d.device_id.starts_with("sw2")) {
        d.tables
            .get_mut("neighbor")
            .unwrap()
            .retain(|r| r.get("local_if") != Some("Gi1/0/2"));
    }
    after.retain(|d| d.device_id != "fw1");
    after.push(device(
        "sw3",
        "192.0.2.3",
        "cisco_ios",
        "switch",
        vec![(
            "device",
            vec![row(
                "show_version",
                &[
                    ("hostname", "SW3"),
                    ("serial", "FAKE0000004"),
                    ("model", "WS-C2960X-24TS-L"),
                ],
            )],
        )],
    ));
    let (gb, ga) = (build(&before), build(&after));
    let d = diff::diff(
        diff::Side {
            graph: &gb,
            devices: &before,
        },
        diff::Side {
            graph: &ga,
            devices: &after,
        },
    );
    let has = |kind: &str, change: &str, needle: &str| {
        d.changes.iter().any(|c| {
            c.kind == kind
                && c.change == change
                && (c.subject.contains(needle)
                    || c.after.contains(needle)
                    || c.before.contains(needle))
        })
    };
    assert!(
        has("device", "changed", "SW1-CORE"),
        "renamed, not lost and new: {:#?}",
        d.changes
    );
    assert!(!has("device", "lost", "SW1") && !has("device", "new", "SW1-CORE"));
    assert!(has("device", "new", "SW3"));
    assert!(has("device", "lost", "FW1"));
    assert!(has("link", "lost", "SW1 Gi1/0/1"), "{:#?}", d.changes);
    assert!(has("neighbor", "lost", "SW1 Gi1/0/1"));
    assert!(has("routing_neighbor", "changed", "INIT/DROTHER"));
    assert!(has("route", "new", "SW1 203.0.113.0/24"));
    // The bundle and the stack did not change, and are not reported.
    assert!(
        !d.changes
            .iter()
            .any(|c| c.subject.contains("Po1") || c.subject.contains("Port-channel1")),
        "{:#?}",
        d.changes
    );
    let count = |kind: &str| d.counts.iter().find(|c| c.kind == kind).unwrap().clone();
    assert_eq!(
        (
            count("device").new,
            count("device").lost,
            count("device").changed
        ),
        (1, 1, 1)
    );
    // The same run against itself: nothing.
    let same = diff::diff(
        diff::Side {
            graph: &gb,
            devices: &before,
        },
        diff::Side {
            graph: &gb,
            devices: &before,
        },
    );
    assert!(same.changes.is_empty(), "{:#?}", same.changes);
}

/// An IPsec tunnel between two collected routers reaches the crawl
/// view as a tunnel naming its far device, so the diagram can draw it.
#[test]
fn a_tunnel_between_two_routers_is_in_the_view_with_its_far_end() {
    let r = |id: &str, name: &str, serial: &str, me: &str, peer: &str| {
        device(
            id,
            me,
            "cisco_ios",
            "router",
            vec![
                (
                    "device",
                    vec![row(
                        "show_version",
                        &[("hostname", name), ("serial", serial)],
                    )],
                ),
                (
                    "ip_address",
                    vec![row(
                        "show_ip_interface_brief",
                        &[("interface", "Gi0/0"), ("ip", me), ("prefixlen", "30")],
                    )],
                ),
                (
                    "tunnel",
                    vec![row(
                        "show_crypto_ipsec_sa",
                        &[("name", "Tunnel10"), ("local_ip", me), ("remote_ip", peer)],
                    )],
                ),
            ],
        )
    };
    let devices = vec![
        r("hq", "HQ-R1", "FAKEHQ00001", "198.51.100.1", "203.0.113.1"),
        r(
            "br",
            "BRANCH-R1",
            "FAKEBR00001",
            "203.0.113.1",
            "198.51.100.1",
        ),
    ];
    let view = crawl_view::view(&build(&devices));
    let hq = view.devices.iter().find(|d| d.hostname == "HQ-R1").unwrap();
    let t = &hq.details.tunnels;
    assert_eq!(t.len(), 1, "{t:?}");
    assert_eq!(
        (
            t[0].kind.as_str(),
            t[0].name.as_deref(),
            t[0].remote.as_deref(),
            t[0].peer.as_deref()
        ),
        (
            "ipsec",
            Some("Tunnel10"),
            Some("203.0.113.1"),
            Some("BRANCH-R1")
        )
    );
    let json = serde_json::to_value(hq).unwrap();
    assert_eq!(
        json["tunnels"][0]["peer"], "BRANCH-R1",
        "the page reads it at the top of the device, where details are flattened"
    );
}

/// A router's IKE SA and its IPsec SAs to one peer are one tunnel: the
/// IKE row names the peer, the IPsec row the tunnel interface, and the
/// tunnel keeps the interface's name. A second peer is a second tunnel.
#[test]
fn a_tunnel_s_ike_and_ipsec_rows_are_one_tunnel_named_after_the_tunnel() {
    let rtr = device(
        "hq",
        "198.51.100.1",
        "cisco_ios",
        "router",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "HQ-R1"), ("serial", "FAKEHQ00002")],
                )],
            ),
            (
                "tunnel",
                vec![
                    row(
                        "show_crypto_ikev2_sa",
                        &[
                            ("name", "203.0.113.1"),
                            ("kind", "ike"),
                            ("local_ip", "198.51.100.1"),
                            ("remote_ip", "203.0.113.1"),
                            ("state", "up"),
                        ],
                    ),
                    row(
                        "show_crypto_ipsec_sa",
                        &[
                            ("name", "Tunnel10"),
                            ("kind", "ipsec"),
                            ("local_ip", "198.51.100.1"),
                            ("remote_ip", "203.0.113.1"),
                            ("state", "up"),
                        ],
                    ),
                    row(
                        "show_crypto_ipsec_sa",
                        &[
                            ("name", "Tunnel11"),
                            ("kind", "ipsec"),
                            ("local_ip", "198.51.100.1"),
                            ("remote_ip", "203.0.113.2"),
                            ("state", "up"),
                        ],
                    ),
                ],
            ),
        ],
    );
    let g = build(&[rtr]);
    let mut t: Vec<(Option<&str>, Option<&str>, Option<&str>)> = g
        .overlays
        .iter()
        .map(|o| {
            (
                o.name.as_deref(),
                o.local_ip.as_deref(),
                o.remote_ip.as_deref(),
            )
        })
        .collect();
    t.sort();
    assert_eq!(
        t,
        vec![
            (Some("Tunnel10"), Some("198.51.100.1"), Some("203.0.113.1")),
            (Some("Tunnel11"), Some("198.51.100.1"), Some("203.0.113.2"))
        ],
        "{:#?}",
        g.overlays
    );
}

/// A firewall that names no MAC of its own in anything it answers
/// and sends no LLDP. The switch's ARP table has its address, and the MAC
/// that address resolves to is learned on one port — that is where it is.
#[test]
fn a_device_with_no_mac_of_its_own_is_placed_through_the_arp_entry_for_its_address() {
    let sw = device(
        "sw",
        "192.0.2.7",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "SW1"), ("serial", "FAKE0000071")],
                )],
            ),
            (
                "arp",
                vec![
                    row(
                        "show_ip_arp",
                        &[
                            ("ip", "192.0.2.1"),
                            ("mac", "0000.0000.0a01"),
                            ("interface", "Vlan1"),
                        ],
                    ),
                    // An address both collected boxes claim says nothing about either.
                    row(
                        "show_ip_arp",
                        &[
                            ("ip", "192.0.2.9"),
                            ("mac", "0000.0000.0a09"),
                            ("interface", "Vlan1"),
                        ],
                    ),
                ],
            ),
            (
                "mac_table",
                vec![
                    row(
                        "show_mac_address_table",
                        &[
                            ("mac", "0000.0000.0a01"),
                            ("interface", "Gi0/1"),
                            ("vlan", "1"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                    row(
                        "show_mac_address_table",
                        &[
                            ("mac", "0000.0000.0a02"),
                            ("interface", "Gi0/1"),
                            ("vlan", "1"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                    row(
                        "show_mac_address_table",
                        &[
                            ("mac", "0000.0000.0a09"),
                            ("interface", "Gi0/2"),
                            ("vlan", "1"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                ],
            ),
            (
                "ip_address",
                vec![
                    row(
                        "show_ip_interface_brief",
                        &[
                            ("interface", "Vlan1"),
                            ("ip", "192.0.2.7"),
                            ("prefixlen", "24"),
                        ],
                    ),
                    row(
                        "show_ip_interface_brief",
                        &[
                            ("interface", "Vlan9"),
                            ("ip", "192.0.2.9"),
                            ("prefixlen", "24"),
                        ],
                    ),
                ],
            ),
        ],
    );
    let fw = device(
        "fw",
        "192.0.2.1",
        "fortios",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "get_system_status",
                    &[("hostname", "FW1"), ("serial", "FGTFAKE0000001")],
                )],
            ),
            (
                "interface",
                vec![
                    row("get_system_interface", &[("name", "internal")]),
                    row("get_system_interface", &[("name", "dmz")]),
                ],
            ),
            (
                "ip_address",
                vec![
                    row(
                        "get_system_interface",
                        &[
                            ("interface", "internal"),
                            ("ip", "192.0.2.1"),
                            ("prefixlen", "255.255.255.0"),
                        ],
                    ),
                    row(
                        "get_system_interface",
                        &[
                            ("interface", "dmz"),
                            ("ip", "192.0.2.9"),
                            ("prefixlen", "255.255.255.0"),
                        ],
                    ),
                ],
            ),
        ],
    );
    let g = build(&[sw, fw]);
    let (sw, fw) = (
        node_named(&g, "SW1").id.clone(),
        node_named(&g, "FW1").clone(),
    );
    assert_eq!(
        fw.macs.iter().collect::<Vec<_>>(),
        vec!["000000000a01"],
        "only the address FW1 alone claims gives it a MAC"
    );
    let placed: Vec<&Link> = g
        .links
        .iter()
        .filter(|l| l.kind == LinkKind::InferredMac && l.b.node == fw.id)
        .collect();
    assert_eq!(placed.len(), 1, "{:?}", g.links);
    assert_eq!(
        (placed[0].a.node.as_str(), placed[0].a.port.as_deref()),
        (sw.as_str(), Some("GigabitEthernet0/1"))
    );
}

/// A FortiGate's managed FortiAPs. One is also named by a switch's
/// CDP and is one node, not two; one says over its own LLDP which switch
/// port it is on — a cable; none is cabled to the FortiGate, whose tunnel
/// to each is control, not a wire.
#[test]
fn a_controllers_access_points_are_nodes_with_the_uplinks_they_report() {
    let sw = device(
        "sw",
        "192.0.2.7",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "SW1"), ("serial", "FAKE0000071")],
                )],
            ),
            (
                "neighbor",
                vec![row(
                    "show_cdp_neighbors_detail",
                    &[
                        ("local_if", "Gi0/8"),
                        ("rem_sysname", "AP-OFFICE"),
                        ("rem_port_id", "Ethernet1"),
                        ("rem_mgmt_ip", "192.0.2.23"),
                        ("rem_platform", "cisco PU431F"),
                        ("proto", "cdp"),
                    ],
                )],
            ),
        ],
    );
    let ap = |name: &str, ip: &str, mac: &str, sw: &str, port: &str| {
        let mut cols = vec![
            ("ap_name", name),
            ("ap_ip", ip),
            ("ap_mac", mac),
            ("model", "FP231F"),
            ("state", "connected"),
        ];
        if !sw.is_empty() {
            cols.push(("nbr_switch", sw));
            cols.push(("nbr_port", port));
        }
        row("get_wireless_controller_wtp_status", &cols)
    };
    let fw = device(
        "fw",
        "192.0.2.1",
        "fortios",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "get_system_status",
                    &[("hostname", "FW1"), ("serial", "FGTFAKE0000001")],
                )],
            ),
            (
                "ap",
                vec![
                    ap("AP-OFFICE", "192.0.2.23", "00:00:00:00:00:a0", "", ""),
                    ap(
                        "AP-GARAGE",
                        "192.0.2.22",
                        "00:00:00:00:02:68",
                        "LAB-ACC-SW",
                        "Port 3",
                    ),
                ],
            ),
        ],
    );
    let g = build(&[sw, fw]);
    let named: Vec<&Node> = g.nodes.iter().filter(|n| n.name == "AP-OFFICE").collect();
    assert_eq!(
        named.len(),
        1,
        "one node for the AP both the switch and the controller name: {:?}",
        g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
    assert_eq!(named[0].role.as_deref(), Some("ap"));
    let garage = node_named(&g, "AP-GARAGE");
    assert_eq!(
        (garage.role.as_deref(), garage.mgmt_ip.as_deref()),
        (Some("ap"), Some("192.0.2.22"))
    );
    let acc = node_named(&g, "LAB-ACC-SW");
    let up: Vec<&Link> = g
        .links
        .iter()
        .filter(|l| [&l.a.node, &l.b.node].contains(&&garage.id))
        .collect();
    assert_eq!(up.len(), 1, "{up:?}");
    let sw_end = if up[0].a.node == acc.id {
        &up[0].a
    } else {
        &up[0].b
    };
    assert_eq!(
        (sw_end.node.as_str(), sw_end.port.as_deref()),
        (acc.id.as_str(), Some("Port 3"))
    );
    let fw = node_named(&g, "FW1").id.clone();
    assert!(
        !g.links
            .iter()
            .any(|l| [&l.a.node, &l.b.node].contains(&&fw)),
        "no cable to the controller: {:?}",
        g.links
    );
    // The review sees them as access points. The garage AP hangs off
    // a switch nobody collected, so it is drawn as a device of its own — reported,
    // not reached — rather than listed as not visited, and its cable is on the page.
    let view = corelens_topology::crawl_view::view(&g);
    let seen = view
        .devices
        .iter()
        .find(|d| d.hostname == "AP-GARAGE")
        .expect("the AP in the review");
    assert_eq!(format!("{:?}", seen.class), "AccessPoint");
    assert_eq!(format!("{:?}", seen.reached_by), "Reported");
    assert!(!view.not_visited.iter().any(|n| n.short_name == "AP-GARAGE"));
}

/// Devices only a firewall's ARP table places — a Wi-Fi or IoT
/// VLAN behind it — are endpoints on that interface. A host a switch has
/// placed on a port of its own stays there.
#[test]
fn hosts_only_a_firewalls_arp_knows_hang_off_its_interface() {
    let sw = device(
        "sw",
        "192.0.2.7",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "SW1"), ("serial", "FAKE0000071")],
                )],
            ),
            (
                "mac_table",
                vec![row(
                    "show_mac_address_table",
                    &[
                        ("mac", "0000.0000.0501"),
                        ("interface", "Gi0/5"),
                        ("vlan", "1"),
                        ("type", "DYNAMIC"),
                    ],
                )],
            ),
        ],
    );
    let fw = device(
        "fw",
        "192.0.2.1",
        "fortios",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "get_system_status",
                    &[("hostname", "FW1"), ("serial", "FGTFAKE0000001")],
                )],
            ),
            (
                "arp",
                vec![
                    row(
                        "get_system_arp",
                        &[
                            ("ip", "198.51.100.5"),
                            ("mac", "00:00:00:00:07:05"),
                            ("interface", "IoT"),
                        ],
                    ),
                    row(
                        "get_system_arp",
                        &[
                            ("ip", "198.51.100.6"),
                            ("mac", "00:00:00:00:07:06"),
                            ("interface", "IoT"),
                        ],
                    ),
                    // The switch placed this one on a port of its own; it stays there.
                    row(
                        "get_system_arp",
                        &[
                            ("ip", "192.0.2.51"),
                            ("mac", "00:00:00:00:05:01"),
                            ("interface", "internal"),
                        ],
                    ),
                ],
            ),
        ],
    );
    let g = build(&[sw, fw]);
    let fw_id = node_named(&g, "FW1").id.clone();
    let behind: Vec<&Endpoint> = g.endpoints.iter().filter(|e| e.switch == fw_id).collect();
    assert_eq!(behind.len(), 2, "{:?}", g.endpoints);
    assert!(behind.iter().all(|e| e.port == "IoT"), "{behind:?}");
    assert_eq!(
        behind
            .iter()
            .filter_map(|e| e.ip.as_deref())
            .collect::<Vec<_>>(),
        vec!["198.51.100.5", "198.51.100.6"]
    );
    let on_switch = g
        .endpoints
        .iter()
        .find(|e| e.mac == "000000000501")
        .expect("the switch's own");
    assert_eq!(on_switch.switch, node_named(&g, "SW1").id);
    // The review lists them under the firewall, with the maker the MAC's prefix names.
    let view = corelens_topology::crawl_view::view(&g);
    let fw = view.devices.iter().find(|d| d.hostname == "FW1").unwrap();
    assert_eq!(fw.attached.len(), 2);
    assert!(
        fw.attached
            .iter()
            .all(|a| a.port == "IoT" && a.vendor.is_some()),
        "{:?}",
        fw.attached
    );
}

/// The review's devices carry their distance from the seed, which
/// is the row the page draws them on. A firewall seeded, a switch behind
/// it by LLDP, a second switch behind that: hops 0, 1, 2. A device no
/// link reaches is one row past the furthest.
#[test]
fn the_view_counts_hops_from_the_seed_over_the_links() {
    let lldp = |local: &str, name: &str, port: &str| {
        row(
            "show_lldp_neighbors_detail",
            &[
                ("local_if", local),
                ("rem_sysname", name),
                ("rem_port_id", port),
                ("proto", "lldp"),
            ],
        )
    };
    let fw = device(
        "fw",
        "192.0.2.1",
        "fortios",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "get_system_status",
                    &[("hostname", "FW1"), ("serial", "FGTFAKE0000001")],
                )],
            ),
            ("neighbor", vec![lldp("internal", "SW1", "Gi0/9")]),
        ],
    );
    let sw1 = device(
        "sw1",
        "192.0.2.7",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "SW1"), ("serial", "FAKE0000071")],
                )],
            ),
            (
                "neighbor",
                vec![
                    lldp("Gi0/9", "FW1", "internal"),
                    lldp("Gi0/1", "SW2", "port24"),
                ],
            ),
        ],
    );
    let sw2 = device(
        "sw2",
        "192.0.2.203",
        "fortiswitch",
        "switch",
        vec![(
            "device",
            vec![row(
                "get_system_status",
                &[("hostname", "SW2"), ("serial", "FSWFAKE0000001")],
            )],
        )],
    );
    let alone = device(
        "alone",
        "192.0.2.99",
        "cisco_ios",
        "switch",
        vec![(
            "device",
            vec![row(
                "show_version",
                &[("hostname", "ALONE"), ("serial", "FAKE0000099")],
            )],
        )],
    );
    let g = build(&[fw, sw1, sw2, alone]);
    let opts = corelens_topology::crawl_view::ViewOptions {
        seeds: vec!["192.0.2.1".into()],
        ..Default::default()
    };
    let view = corelens_topology::crawl_view::view_with(&g, &opts);
    let hops = |name: &str| {
        view.devices
            .iter()
            .find(|d| d.hostname == name)
            .unwrap_or_else(|| panic!("{name}"))
            .hops
    };
    assert_eq!((hops("FW1"), hops("SW1"), hops("SW2")), (0, 1, 2));
    assert_eq!(hops("ALONE"), 3, "unreached: one past the furthest");
    // No seed named: the best-connected collected device is hop 0.
    let view = corelens_topology::crawl_view::view(&g);
    let hops = |name: &str| {
        view.devices
            .iter()
            .find(|d| d.hostname == name)
            .unwrap()
            .hops
    };
    assert_eq!(
        (hops("SW1"), hops("FW1"), hops("SW2"), hops("ALONE")),
        (0, 1, 1, 2)
    );
}

// ------------------------------------------------- the sweep's findings

/// `00:00:00:00:00:00` is what an unslaved bond or a GRE tap
/// reports; it identifies nothing.
#[test]
fn an_all_zero_mac_does_not_merge_two_boxes() {
    let host = |id: &str, name: &str, ip: &str| {
        device(
            id,
            ip,
            "linux",
            "host",
            vec![
                ("device", vec![row("hostnamectl", &[("hostname", name)])]),
                (
                    "interface",
                    vec![
                        row(
                            "ip_link",
                            &[("interface", "bond0"), ("mac", "00:00:00:00:00:00")],
                        ),
                        row(
                            "ip_link",
                            &[
                                ("interface", "eth0"),
                                (
                                    "mac",
                                    format!("00:00:5e:00:53:{}", &id[id.len() - 2..]).as_str(),
                                ),
                            ],
                        ),
                    ],
                ),
            ],
        )
    };
    let g = build(&[
        host("host-a1", "HOST-A", "192.0.2.11"),
        host("host-b2", "HOST-B", "192.0.2.12"),
    ]);
    assert_eq!(
        g.nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Collected)
            .count(),
        2,
        "{:?}",
        g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
}

/// Two neighbours whose names share a first label are two devices.
#[test]
fn two_neighbours_sharing_a_first_label_are_two_placeholders() {
    let sw = device(
        "sw",
        "192.0.2.7",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "SW1"), ("serial", "FAKE0000071")],
                )],
            ),
            (
                "neighbor",
                vec![
                    row(
                        "show_lldp_neighbors_detail",
                        &[
                            ("local_if", "Gi1/0/1"),
                            ("rem_sysname", "ap1.site-a.example.net"),
                            ("rem_chassis_id", "0000.0000.0a01"),
                            ("rem_mgmt_ip", "10.1.0.5"),
                            ("rem_port_id", "eth0"),
                            ("proto", "lldp"),
                        ],
                    ),
                    row(
                        "show_lldp_neighbors_detail",
                        &[
                            ("local_if", "Gi1/0/2"),
                            ("rem_sysname", "ap1.site-b.example.net"),
                            ("rem_chassis_id", "0000.0000.0b01"),
                            ("rem_mgmt_ip", "10.2.0.5"),
                            ("rem_port_id", "eth0"),
                            ("proto", "lldp"),
                        ],
                    ),
                ],
            ),
        ],
    );
    let g = build(&[sw]);
    let aps: Vec<&Node> = g
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Neighbor)
        .collect();
    assert_eq!(
        aps.len(),
        2,
        "{:?}",
        g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
    assert_eq!(g.links.len(), 2);
}

/// One cable, whichever end was collected first — the first claim
/// knows no far port (a MAC port-id the far side's table lacks), the
/// reverse claim knows both.
#[test]
fn a_half_known_claim_and_its_reverse_are_one_link_in_either_order() {
    let make = || {
        let sw1 = device(
            "sw1",
            "192.0.2.1",
            "cisco_ios",
            "switch",
            vec![
                (
                    "device",
                    vec![row(
                        "show_version",
                        &[("hostname", "SW1"), ("serial", "FAKE0000001")],
                    )],
                ),
                (
                    "neighbor",
                    vec![row(
                        "show_lldp_neighbors_detail",
                        &[
                            ("local_if", "Gi1/0/1"),
                            ("rem_sysname", "SW2"),
                            ("rem_chassis_id", "0000.0000.0002"),
                            ("rem_port_id", "0000.0000.00f2"),
                            ("proto", "lldp"),
                        ],
                    )],
                ),
            ],
        );
        let sw2 = device(
            "sw2",
            "192.0.2.2",
            "cisco_ios",
            "switch",
            vec![
                (
                    "device",
                    vec![
                        row(
                            "show_version",
                            &[("hostname", "SW2"), ("serial", "FAKE0000002")],
                        ),
                        row(
                            "show_version",
                            &[("hostname", "SW2"), ("base_mac", "0000.0000.0002")],
                        ),
                    ],
                ),
                (
                    "neighbor",
                    vec![row(
                        "show_lldp_neighbors_detail",
                        &[
                            ("local_if", "Gi1/0/2"),
                            ("rem_sysname", "SW1"),
                            ("rem_port_id", "Gi1/0/1"),
                            ("proto", "lldp"),
                        ],
                    )],
                ),
            ],
        );
        (sw1, sw2)
    };
    let (a, b) = make();
    let one = build(&[a, b]);
    let (a, b) = make();
    let other = build(&[b, a]);
    for g in [&one, &other] {
        let links: Vec<&Link> = g
            .links
            .iter()
            .filter(|l| l.kind == LinkKind::Lldp)
            .collect();
        assert_eq!(links.len(), 1, "{links:?}");
        assert!(
            links[0].both_directions && links[0].confidence == 1.0,
            "{links:?}"
        );
    }
}

/// A neighbour a router names by CDP, whose address is in the
/// router's ARP, is that neighbour — not an endpoint behind the router.
#[test]
fn a_known_neighbour_is_not_also_an_endpoint_behind_its_router() {
    let r1 = device(
        "r1",
        "10.0.0.1",
        "cisco_ios",
        "router",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "R1"), ("serial", "FAKE0000001")],
                )],
            ),
            (
                "neighbor",
                vec![row(
                    "show_cdp_neighbors_detail",
                    &[
                        ("local_if", "Gi0/1"),
                        ("rem_sysname", "R2"),
                        ("rem_port_id", "Gi0/1"),
                        ("rem_mgmt_ip", "10.0.0.2"),
                        ("proto", "cdp"),
                    ],
                )],
            ),
            (
                "arp",
                vec![row(
                    "show_ip_arp",
                    &[
                        ("ip", "10.0.0.2"),
                        ("mac", "0000.0000.0002"),
                        ("interface", "Gi0/1"),
                    ],
                )],
            ),
        ],
    );
    let g = build(&[r1]);
    assert!(g.endpoints.is_empty(), "{:?}", g.endpoints);
}

/// A known box placed on a crowded port does not hide the crowd
/// it shares the port with; Two strangers on a port are two
/// endpoints.
#[test]
fn a_placed_box_leaves_the_crowd_and_two_strangers_are_two_endpoints() {
    let sw = device(
        "sw",
        "192.0.2.7",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "SW1"), ("serial", "FAKE0000071")],
                )],
            ),
            (
                "mac_table",
                vec![
                    row(
                        "show_mac_address_table",
                        &[
                            ("mac", "0000.0000.00fe"),
                            ("interface", "Gi0/5"),
                            ("vlan", "1"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                    row(
                        "show_mac_address_table",
                        &[
                            ("mac", "0000.0000.0a01"),
                            ("interface", "Gi0/5"),
                            ("vlan", "1"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                    row(
                        "show_mac_address_table",
                        &[
                            ("mac", "0000.0000.0a02"),
                            ("interface", "Gi0/5"),
                            ("vlan", "1"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                    row(
                        "show_mac_address_table",
                        &[
                            ("mac", "0000.0000.0a03"),
                            ("interface", "Gi0/5"),
                            ("vlan", "1"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                    row(
                        "show_mac_address_table",
                        &[
                            ("mac", "0000.0000.0b01"),
                            ("interface", "Gi0/6"),
                            ("vlan", "1"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                    row(
                        "show_mac_address_table",
                        &[
                            ("mac", "0000.0000.0b02"),
                            ("interface", "Gi0/6"),
                            ("vlan", "1"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                ],
            ),
        ],
    );
    let fw = device(
        "fw",
        "192.0.2.1",
        "cisco_asa",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "FW1"), ("serial", "FAKEFW0001")],
                )],
            ),
            (
                "interface",
                vec![row(
                    "show_interface",
                    &[("interface", "inside"), ("mac", "0000.0000.00fe")],
                )],
            ),
        ],
    );
    let g = build(&[sw, fw]);
    let fw_id = node_named(&g, "FW1").id.clone();
    assert!(
        g.links
            .iter()
            .any(|l| l.kind == LinkKind::InferredMac && l.b.node == fw_id),
        "the firewall is placed"
    );
    let on5: Vec<&Endpoint> = g
        .endpoints
        .iter()
        .filter(|e| e.port == "GigabitEthernet0/5")
        .collect();
    assert_eq!(on5.len(), 3, "the crowd beside it: {:?}", g.endpoints);
    assert!(
        g.nodes.iter().any(|n| n.kind == NodeKind::UnknownSwitch),
        "and the switch it must be behind"
    );
    let on6: Vec<&Endpoint> = g
        .endpoints
        .iter()
        .filter(|e| e.port == "GigabitEthernet0/6")
        .collect();
    assert_eq!(
        on6.len(),
        2,
        "two strangers are two endpoints: {:?}",
        g.endpoints
    );
}

/// A 9800's `show ap cdp neighbors` names the switch by its CDP
/// device-id and address; the address is what finds the switch when the
/// name differs from the switch's own hostname. The builder asked the row
/// for columns nothing fed, so the switch was a placeholder beside itself.
#[test]
fn an_access_points_uplink_finds_its_switch_by_the_address_the_controller_reports() {
    let sw = device(
        "sw",
        "192.0.2.7",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "LAB-ACC-SW"), ("serial", "FAKE0000071")],
                )],
            ),
            (
                "ip_address",
                vec![row(
                    "show_ip_interface_brief",
                    &[
                        ("interface", "Vlan1"),
                        ("ip", "192.0.2.7"),
                        ("prefixlen", "24"),
                    ],
                )],
            ),
        ],
    );
    let wlc = device(
        "wlc",
        "192.0.2.9",
        "cisco_ios",
        "wlc",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "WLC1"), ("serial", "FAKE0000090")],
                )],
            ),
            (
                "ap",
                vec![row(
                    "show_ap_cdp_neighbors",
                    &[
                        ("ap_name", "AP-HALL"),
                        ("ap_ip", "192.0.2.31"),
                        ("nbr_switch", "acc-sw.lab.example"),
                        ("nbr_ip", "192.0.2.7"),
                        ("nbr_port", "Gi1/0/12"),
                    ],
                )],
            ),
        ],
    );
    let g = build(&[sw, wlc]);
    let ap = node_named(&g, "AP-HALL");
    let acc = node_named(&g, "LAB-ACC-SW");
    assert!(
        !g.nodes.iter().any(|n| n.name.starts_with("acc-sw")),
        "no placeholder for the switch the AP named: {:?}",
        g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
    let up: Vec<&Link> = g
        .links
        .iter()
        .filter(|l| [&l.a.node, &l.b.node].contains(&&ap.id))
        .collect();
    assert_eq!(up.len(), 1, "{up:?}");
    let sw_end = if up[0].a.node == acc.id {
        &up[0].a
    } else {
        &up[0].b
    };
    assert_eq!(
        (sw_end.node.as_str(), sw_end.port.as_deref()),
        (acc.id.as_str(), Some("GigabitEthernet1/0/12"))
    );
}

/// The same subnet in two VRFs is two subnets. R1 and R2 both have
/// 10.0.0.0/24, R1's in VRF A and R2's in VRF B — no adjacency; both have
/// 10.1.0.0/24 in VRF A — one adjacency, in VRF A.
#[test]
fn a_shared_subnet_is_an_adjacency_only_within_one_vrf() {
    let ipr = |iface: &str, ip: &str, vrf: &str| {
        row(
            "show_ip_interface_brief",
            &[
                ("interface", iface),
                ("ip", ip),
                ("prefixlen", "24"),
                ("vrf", vrf),
            ],
        )
    };
    let r1 = device(
        "r1",
        "192.0.2.1",
        "cisco_ios",
        "router",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "R1"), ("serial", "FAKER10001")],
                )],
            ),
            (
                "ip_address",
                vec![
                    ipr("Gi0/0", "10.0.0.1", "A"),
                    ipr("Gi0/1", "10.1.0.1", "A"),
                    ipr("Gi0/9", "192.0.2.1", ""),
                ],
            ),
        ],
    );
    let r2 = device(
        "r2",
        "192.0.2.2",
        "cisco_ios",
        "router",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "R2"), ("serial", "FAKER20001")],
                )],
            ),
            (
                "ip_address",
                vec![
                    ipr("Gi0/0", "10.0.0.2", "B"),
                    ipr("Gi0/1", "10.1.0.2", "A"),
                    ipr("Gi0/9", "192.0.2.2", ""),
                ],
            ),
        ],
    );
    let g = build(&[r1, r2]);
    assert!(
        g.l3.iter().all(|a| a.subnet != "10.0.0.0/24"),
        "10.0.0.0/24 is in two VRFs: {:?}",
        g.l3
    );
    let shared: Vec<&L3Adjacency> = g.l3.iter().filter(|a| a.subnet == "10.1.0.0/24").collect();
    assert_eq!(shared.len(), 1, "{:?}", g.l3);
    assert_eq!(shared[0].vrf.as_deref(), Some("A"));
    let global: Vec<&L3Adjacency> = g.l3.iter().filter(|a| a.subnet == "192.0.2.0/24").collect();
    assert_eq!((global.len(), global[0].vrf.as_deref()), (1, None));
}

/// IOS's `show ip interface brief` and NX-OS's JSON give an address with
/// no prefix length; the connected route on the same interface gives it.
/// Two routers on a /31 that only their routing tables describe are one
/// adjacency on that /31.
#[test]
fn an_address_without_its_length_takes_it_from_the_connected_route() {
    let ipr = |iface: &str, ip: &str| {
        row(
            "show_ip_interface_brief",
            &[("interface", iface), ("ip", ip)],
        )
    };
    let connected = |prefix: &str, mask: &str, iface: &str| {
        row(
            "show_ip_route",
            &[
                ("prefix", prefix),
                ("mask", mask),
                ("proto", "C"),
                ("interface", iface),
            ],
        )
    };
    let local = |prefix: &str, iface: &str| {
        row(
            "show_ip_route",
            &[
                ("prefix", prefix),
                ("mask", "32"),
                ("proto", "L"),
                ("interface", iface),
            ],
        )
    };
    let r1 = device(
        "r1",
        "192.0.2.1",
        "cisco_ios",
        "router",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "R1"), ("serial", "FAKER10001")],
                )],
            ),
            ("ip_address", vec![ipr("TwentyFiveGigE1/0/1", "10.0.1.6")]),
            (
                "route",
                vec![
                    connected("10.0.1.6", "31", "TwentyFiveGigE1/0/1"),
                    local("10.0.1.6", "TwentyFiveGigE1/0/1"),
                ],
            ),
        ],
    );
    let r2 = device(
        "r2",
        "192.0.2.2",
        "cisco_ios",
        "router",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "R2"), ("serial", "FAKER20001")],
                )],
            ),
            ("ip_address", vec![ipr("TwentyFiveGigE1/1/2", "10.0.1.7")]),
            (
                "route",
                vec![
                    connected("10.0.1.6", "31", "TwentyFiveGigE1/1/2"),
                    local("10.0.1.7", "TwentyFiveGigE1/1/2"),
                ],
            ),
        ],
    );
    let g = build(&[r1, r2]);
    let shared: Vec<&L3Adjacency> = g.l3.iter().filter(|a| a.subnet == "10.0.1.6/31").collect();
    assert_eq!(shared.len(), 1, "{:?}", g.l3);
}

/// An AP a controller reports hanging off a switch nobody collected
/// is two uncollected nodes and one cable. The review used to list the AP
/// as not visited and draw no cable, since only collected devices carry
/// neighbours. Now the AP is a device of its own — reported, not reached —
/// with the switch among its neighbours, so the cable is on the page.
#[test]
fn a_cable_between_two_uncollected_neighbours_reaches_the_review() {
    let fw = device(
        "fw",
        "192.0.2.1",
        "fortios",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "get_system_status",
                    &[("hostname", "FW1"), ("serial", "FGTFAKE0000001")],
                )],
            ),
            (
                "ap",
                vec![row(
                    "get_wireless_controller_wtp_status",
                    &[
                        ("ap_name", "AP-GARAGE"),
                        ("ap_ip", "192.0.2.22"),
                        ("ap_mac", "00:00:00:00:02:68"),
                        ("model", "FP231F"),
                        ("state", "connected"),
                        ("nbr_switch", "LAB-ACC-SW"),
                        ("nbr_port", "Port 3"),
                    ],
                )],
            ),
        ],
    );
    let g = build(&[fw]);
    let garage = node_named(&g, "AP-GARAGE");
    let acc = node_named(&g, "LAB-ACC-SW");
    assert_eq!(
        (garage.kind, acc.kind),
        (NodeKind::Neighbor, NodeKind::Neighbor)
    );
    assert_eq!(
        g.links
            .iter()
            .filter(|l| [&l.a.node, &l.b.node].contains(&&garage.id))
            .count(),
        1
    );
    let view = corelens_topology::crawl_view::view(&g);
    let ap = view
        .devices
        .iter()
        .find(|d| d.hostname == "AP-GARAGE")
        .expect("the AP drawn as a device of its own");
    assert_eq!(format!("{:?}", ap.reached_by), "Reported");
    assert!(
        ap.neighbors.iter().any(
            |n| n.short_name == "LAB-ACC-SW" && n.remote_interface.as_deref() == Some("Port 3")
        ),
        "{:?}",
        ap.neighbors
    );
    let sw = view
        .devices
        .iter()
        .find(|d| d.hostname == "LAB-ACC-SW")
        .expect("the switch it hangs off, drawn too");
    assert_eq!(format!("{:?}", sw.reached_by), "Reported");
    assert!(
        !view
            .not_visited
            .iter()
            .any(|n| n.short_name == "AP-GARAGE" || n.short_name == "LAB-ACC-SW"),
        "{:?}",
        view.not_visited
    );
    // With placeholders off, neither is drawn, as before.
    let bare = corelens_topology::crawl_view::view_with(
        &g,
        &corelens_topology::crawl_view::ViewOptions {
            placeholders: false,
            ..Default::default()
        },
    );
    assert!(!bare.devices.iter().any(|d| d.hostname == "AP-GARAGE"));
}

/// Two routers on one /30 with no CDP or LLDP between them (a
/// routed hand-off, discovery off) are drawn as cabled on those interfaces;
/// the /24 they also share is a LAN, not a cable.
#[test]
fn a_shared_slash_30_is_drawn_as_a_link_when_no_protocol_said_so() {
    let r = |id: &str, name: &str, p2p_if: &str, p2p_ip: &str, lan_ip: &str| {
        device(
            id,
            lan_ip,
            "cisco_ios",
            "router",
            vec![
                (
                    "device",
                    vec![row(
                        "show_version",
                        &[
                            ("hostname", name),
                            ("serial", &format!("FAKE{}", id.to_uppercase())),
                            ("model", "ISR4331/K9"),
                        ],
                    )],
                ),
                (
                    "ip_address",
                    vec![
                        row(
                            "show_ip_interface_brief",
                            &[("interface", p2p_if), ("ip", p2p_ip), ("prefixlen", "30")],
                        ),
                        row(
                            "show_ip_interface_brief",
                            &[
                                ("interface", "GigabitEthernet0/0/0"),
                                ("ip", lan_ip),
                                ("prefixlen", "24"),
                            ],
                        ),
                    ],
                ),
            ],
        )
    };
    let g = build(&[
        r(
            "r1",
            "R1",
            "GigabitEthernet0/0/1",
            "203.0.113.1",
            "198.51.100.1",
        ),
        r(
            "r2",
            "R2",
            "GigabitEthernet0/0/2",
            "203.0.113.2",
            "198.51.100.2",
        ),
    ]);
    let v = crawl_view::view(&g);
    let r1 = v.devices.iter().find(|d| d.hostname == "R1").unwrap();
    let to_r2: Vec<_> = r1
        .neighbors
        .iter()
        .filter(|n| n.short_name == "R2")
        .collect();
    assert_eq!(to_r2.len(), 1, "{:?}", r1.neighbors);
    assert_eq!(
        (
            to_r2[0].local_interface.as_deref(),
            to_r2[0].remote_interface.as_deref(),
            to_r2[0].discovered_by
        ),
        (
            Some("Gi0/0/1"),
            Some("Gi0/0/2"),
            corelens_discover::types::Protocol::Subnet
        )
    );
    let r2 = v.devices.iter().find(|d| d.hostname == "R2").unwrap();
    assert_eq!(
        r2.neighbors.iter().filter(|n| n.short_name == "R1").count(),
        1
    );

    // Between two VLAN interfaces it is a routed neighbour and no cable:
    // the VLAN is carried over some other link.
    let g = build(&[
        r("r1", "R1", "Vlan100", "203.0.113.1", "198.51.100.1"),
        r("r2", "R2", "Vlan100", "203.0.113.2", "198.51.100.2"),
    ]);
    assert!(g.l3.iter().any(|l| l.subnet.ends_with("/30")), "{:?}", g.l3);
    for d in &crawl_view::view(&g).devices {
        assert!(d.neighbors.is_empty(), "{}: {:?}", d.hostname, d.neighbors);
    }
}

/// Two firewalls of an HA pair are two boxes, each collected on its own
/// address: each lists both members' serials in its HA status, and that
/// list is not its own identity. A stack's member list is (one switch).
#[test]
fn the_two_members_of_a_firewall_ha_pair_are_two_nodes() {
    let ha = |me: &str| {
        vec![
            row(
                "get_system_ha_status",
                &[
                    ("serial", "FAKEFGT100F001"),
                    (
                        "role",
                        if me == "fgt-1" {
                            "primary"
                        } else {
                            "secondary"
                        },
                    ),
                    ("name", "FGT-1"),
                ],
            ),
            row(
                "get_system_ha_status",
                &[
                    ("serial", "FAKEFGT100F002"),
                    (
                        "role",
                        if me == "fgt-1" {
                            "secondary"
                        } else {
                            "primary"
                        },
                    ),
                    ("name", "FGT-2"),
                ],
            ),
        ]
    };
    let fgt1 = device(
        "fgt-1",
        "192.0.2.1",
        "fortios",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "get_system_status",
                    &[("hostname", "FGT-1"), ("serial", "FAKEFGT100F001")],
                )],
            ),
            ("ha_pair", ha("fgt-1")),
        ],
    );
    let fgt2 = device(
        "fgt-2",
        "192.0.2.2",
        "fortios",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "get_system_status",
                    &[("hostname", "FGT-2"), ("serial", "FAKEFGT100F002")],
                )],
            ),
            ("ha_pair", ha("fgt-2")),
        ],
    );
    let g = build(&[fgt1, fgt2]);
    let collected: Vec<&str> = g
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Collected)
        .map(|n| n.name.as_str())
        .collect();
    assert_eq!(
        collected,
        ["FGT-1", "FGT-2"],
        "{:?}",
        g.nodes
            .iter()
            .map(|n| (&n.name, &n.device_ids))
            .collect::<Vec<_>>()
    );
    assert!(!node_named(&g, "FGT-1").serials.contains("FAKEFGT100F002"));
}

/// Two runs compared table by table, fact by fact: a trunk whose allowed
/// VLANs changed, an ARP entry that went, a route that appeared; an ARP
/// entry whose age alone moved is no change, and a firewall rule moved to
/// another position is the same rule renumbered, not one lost and one new.
#[test]
fn two_runs_differ_fact_by_fact_in_every_table() {
    let mut before = two_switches();
    {
        let sw1 = before.iter_mut().find(|d| d.device_id == "sw1").unwrap();
        sw1.tables.insert(
            "trunk".into(),
            vec![row(
                "show_interfaces_trunk",
                &[
                    ("interface", "Po13"),
                    ("native_vlan", "1"),
                    ("allowed_vlans", "10,20,30,99"),
                ],
            )],
        );
        sw1.tables.insert(
            "arp".into(),
            vec![
                row(
                    "show_ip_arp",
                    &[
                        ("ip", "192.0.2.50"),
                        ("mac", "0200.0000.0050"),
                        ("age", "3"),
                    ],
                ),
                row(
                    "show_ip_arp",
                    &[
                        ("ip", "192.0.2.51"),
                        ("mac", "0200.0000.0051"),
                        ("age", "1"),
                    ],
                ),
            ],
        );
        sw1.tables.insert(
            "fw_policy".into(),
            vec![row(
                "show_running_security_policy",
                &[("seq", "1"), ("name", "web-out"), ("action", "allow")],
            )],
        );
    }
    let mut after = before.clone();
    {
        let sw1 = after.iter_mut().find(|d| d.device_id == "sw1").unwrap();
        sw1.tables.get_mut("trunk").unwrap()[0]
            .columns
            .insert("allowed_vlans".into(), "10,20,99".into());
        sw1.tables.insert(
            "arp".into(),
            vec![row(
                "show_ip_arp",
                &[
                    ("ip", "192.0.2.50"),
                    ("mac", "0200.0000.0050"),
                    ("age", "17"),
                ],
            )],
        );
        sw1.tables.insert(
            "fw_policy".into(),
            vec![row(
                "show_running_security_policy",
                &[("seq", "2"), ("name", "web-out"), ("action", "allow")],
            )],
        );
        sw1.tables.entry("route".into()).or_default().push(row(
            "show_ip_route",
            &[
                ("prefix", "203.0.113.0"),
                ("mask", "24"),
                ("proto", "S"),
                ("next_hop", "198.51.100.9"),
            ],
        ));
    }
    let (gb, ga) = (build(&before), build(&after));
    let d = diff::diff(
        diff::Side {
            graph: &gb,
            devices: &before,
        },
        diff::Side {
            graph: &ga,
            devices: &after,
        },
    );
    let fact = |table: &str, change: &str| {
        d.facts
            .iter()
            .filter(|f| f.table == table && f.change == change && f.device == "SW1")
            .collect::<Vec<_>>()
    };

    let trunk = fact("trunk", "changed");
    assert_eq!(trunk.len(), 1, "{:#?}", d.facts);
    assert_eq!(trunk[0].key, "Po13");
    assert_eq!(
        trunk[0]
            .columns
            .iter()
            .map(|c| (c.column.as_str(), c.before.as_str(), c.after.as_str()))
            .collect::<Vec<_>>(),
        [("allowed_vlans", "10,20,30,99", "10,20,99")]
    );

    assert_eq!(
        fact("arp", "lost")
            .iter()
            .map(|f| f.key.as_str())
            .collect::<Vec<_>>(),
        ["192.0.2.51"]
    );
    assert!(
        fact("arp", "changed").is_empty(),
        "an age is not a change: {:#?}",
        d.facts
    );
    assert_eq!(fact("route", "new").len(), 1, "{:#?}", d.facts);

    let rule = fact("fw_policy", "changed");
    assert_eq!(
        rule.len(),
        1,
        "renumbered, not lost and new: {:#?}",
        d.facts
    );
    assert_eq!(rule[0].key, "web-out");
    assert!(fact("fw_policy", "new").is_empty() && fact("fw_policy", "lost").is_empty());

    let same = diff::diff(
        diff::Side {
            graph: &gb,
            devices: &before,
        },
        diff::Side {
            graph: &gb,
            devices: &before,
        },
    );
    assert!(same.facts.is_empty(), "{:#?}", same.facts);
}

/// A wireless controller's clients hang off the access points they are
/// associated with, not off the switch port where the controller's uplink
/// learned their MACs.
#[test]
fn a_wireless_client_is_an_endpoint_of_its_access_point() {
    let wlc = device(
        "wlc",
        "192.0.2.10",
        "cisco_ios",
        "wlc",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "WLC-1"), ("serial", "FAKEWLC0001")],
                )],
            ),
            (
                "ap",
                vec![row(
                    "show_ap_summary",
                    &[
                        ("ap_name", "AP-1"),
                        ("ap_ip", "192.0.2.21"),
                        ("ap_mac", "0200.0000.0a01"),
                        ("model", "C9130AXI"),
                    ],
                )],
            ),
            (
                "endpoint",
                vec![row(
                    "show_wireless_client_summary",
                    &[
                        ("mac", "0270.0000.0001"),
                        ("switch", "AP-1"),
                        ("port", "WLAN 1"),
                        ("seen_via", "wireless"),
                    ],
                )],
            ),
        ],
    );
    let core = device(
        "core",
        "192.0.2.1",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "CORE-1"), ("serial", "FAKECORE001")],
                )],
            ),
            (
                "mac_table",
                vec![row(
                    "show_mac_address_table",
                    &[
                        ("vlan", "70"),
                        ("mac", "0270.0000.0001"),
                        ("interface", "Gi1/0/1"),
                        ("type", "DYNAMIC"),
                    ],
                )],
            ),
            (
                "arp",
                vec![row(
                    "show_ip_arp",
                    &[
                        ("ip", "192.0.2.150"),
                        ("mac", "0270.0000.0001"),
                        ("interface", "Vlan70"),
                    ],
                )],
            ),
        ],
    );
    let g = build(&[wlc, core]);
    let client: Vec<&Endpoint> = g
        .endpoints
        .iter()
        .filter(|e| e.mac == "02700000001" || e.mac.replace(['.', ':'], "") == "027000000001")
        .collect();
    assert_eq!(client.len(), 1, "once: {:#?}", g.endpoints);
    let ap = g.nodes.iter().find(|n| n.name == "AP-1").unwrap();
    assert_eq!(client[0].switch, ap.id, "on its AP: {:#?}", g.endpoints);
    assert_eq!(client[0].port, "WLAN 1");
    assert_eq!(
        client[0].ip.as_deref(),
        Some("192.0.2.150"),
        "its address from the ARP table"
    );
}

/// A firewall that speaks no LLDP, cabled twice: its management port to an
/// access switch, where the switch learns that port's MAC, and its inside
/// port to a core switch's routed port, where only the core's ARP entry
/// shows it. Each cable is found with the firewall's own port named; and a
/// device with an LLDP link on one port is still found on another by MAC.
#[test]
fn a_device_without_lldp_is_linked_on_each_port_its_own_macs_are_seen() {
    let fw = device(
        "fw",
        "192.0.2.1",
        "cisco_asa",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "FW-1"), ("serial", "FAKEASA0001")],
                )],
            ),
            (
                "interface",
                vec![
                    row(
                        "show_interface",
                        &[("name", "GigabitEthernet1/2"), ("mac", "0200.5516.0102")],
                    ),
                    row(
                        "show_interface",
                        &[("name", "Management1/1"), ("mac", "0200.5516.0109")],
                    ),
                ],
            ),
        ],
    );
    let core = device(
        "core",
        "192.0.2.2",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "CORE-SW"), ("serial", "FAKECORE001")],
                )],
            ),
            (
                "interface",
                vec![row(
                    "show_interfaces",
                    &[("name", "GigabitEthernet1/0/48"), ("mac", "0200.0c51.0148")],
                )],
            ),
            (
                "arp",
                vec![row(
                    "show_ip_arp",
                    &[
                        ("ip", "10.50.0.1"),
                        ("mac", "0200.5516.0102"),
                        ("interface", "GigabitEthernet1/0/48"),
                    ],
                )],
            ),
        ],
    );
    let acc = device(
        "acc",
        "192.0.2.3",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "ACC-SW"), ("serial", "FAKEACC0001")],
                )],
            ),
            (
                "mac_table",
                vec![row(
                    "show_mac_address_table",
                    &[
                        ("vlan", "99"),
                        ("mac", "0200.5516.0109"),
                        ("interface", "Gi1/0/48"),
                        ("type", "DYNAMIC"),
                    ],
                )],
            ),
        ],
    );
    let g = build(&[fw, core, acc]);
    let id = |n: &str| g.nodes.iter().find(|x| x.name == n).unwrap().id.clone();
    let between = |a: &str, b: &str| {
        g.links
            .iter()
            .filter(|l| {
                (l.a.node == id(a) && l.b.node == id(b)) || (l.a.node == id(b) && l.b.node == id(a))
            })
            .collect::<Vec<_>>()
    };
    let port_of = |l: &Link, n: &str| {
        if l.a.node == id(n) {
            l.a.port.clone()
        } else {
            l.b.port.clone()
        }
    };
    let mgmt = between("ACC-SW", "FW-1");
    assert_eq!(mgmt.len(), 1, "{:#?}", g.links);
    assert_eq!(
        port_of(mgmt[0], "FW-1").as_deref(),
        Some("Management1/1"),
        "the firewall's own port: {:#?}",
        mgmt[0]
    );
    let inside = between("CORE-SW", "FW-1");
    assert_eq!(
        inside.len(),
        1,
        "the routed port's ARP entry: {:#?}",
        g.links
    );
    assert_eq!(
        port_of(inside[0], "FW-1").as_deref(),
        Some("GigabitEthernet1/2")
    );
    assert_eq!(
        port_of(inside[0], "CORE-SW").as_deref(),
        Some("GigabitEthernet1/0/48")
    );
}

/// An ASA names its ports by `nameif` in its ARP table (`inside`), and a
/// Palo Alto's `show system info` gives its management port's MAC: both are
/// cables to their real ports.
#[test]
fn an_asa_nameif_and_a_palo_alto_management_mac_name_their_ports() {
    let fw = device(
        "fw",
        "192.0.2.1",
        "cisco_asa",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "FW-1"), ("serial", "FAKEASA0001")],
                )],
            ),
            (
                "interface",
                vec![row(
                    "show_interface_ip_brief",
                    &[("name", "GigabitEthernet1/2")],
                )],
            ),
            (
                "fw_zone",
                vec![row(
                    "show_nameif",
                    &[
                        ("name", "inside"),
                        ("interfaces", "GigabitEthernet1/2, inside"),
                    ],
                )],
            ),
            (
                "arp",
                vec![row(
                    "show_arp",
                    &[
                        ("ip", "10.50.0.2"),
                        ("mac", "0200.0c51.0130"),
                        ("interface", "inside"),
                    ],
                )],
            ),
        ],
    );
    let core = device(
        "core",
        "192.0.2.2",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "CORE-SW"), ("serial", "FAKECORE001")],
                )],
            ),
            (
                "interface",
                vec![row(
                    "show_interfaces",
                    &[("name", "GigabitEthernet1/0/48"), ("mac", "0200.0c51.0130")],
                )],
            ),
            (
                "mac_table",
                vec![row(
                    "show_mac_address_table",
                    &[
                        ("vlan", "99"),
                        ("mac", "021b.1760.0100"),
                        ("interface", "Gi1/0/47"),
                        ("type", "DYNAMIC"),
                    ],
                )],
            ),
        ],
    );
    let pa = device(
        "pa",
        "192.0.2.3",
        "panos",
        "firewall",
        vec![(
            "device",
            vec![row(
                "show_system_info",
                &[
                    ("hostname", "PA-1"),
                    ("serial", "FAKEPA00001"),
                    ("base_mac", "02:1b:17:60:01:00"),
                    ("mgmt_ip", "192.0.2.3"),
                ],
            )],
        )],
    );
    let g = build(&[fw, core, pa]);
    let id = |n: &str| g.nodes.iter().find(|x| x.name == n).unwrap().id.clone();
    let port_on = |a: &str, b: &str| {
        g.links.iter().find_map(|l| {
            if l.a.node == id(a) && l.b.node == id(b) {
                Some(l.a.port.clone())
            } else if l.b.node == id(a) && l.a.node == id(b) {
                Some(l.b.port.clone())
            } else {
                None
            }
        })
    };
    assert_eq!(
        port_on("FW-1", "CORE-SW"),
        Some(Some("GigabitEthernet1/2".into())),
        "{:#?}",
        g.links
    );
    assert_eq!(
        port_on("PA-1", "CORE-SW"),
        Some(Some("management".into())),
        "{:#?}",
        g.links
    );
}

fn lldp(local: &str, name: &str, chassis: &str, port: &str) -> Row {
    row(
        "show_lldp_neighbors",
        &[
            ("local_if", local),
            ("rem_sysname", name),
            ("rem_chassis_id", chassis),
            ("rem_port_id", port),
            ("proto", "lldp"),
        ],
    )
}

/// A neighbour named like a collected box is that box unless its chassis
/// ID contradicts the box's own chassis (base) MAC. A box whose base MAC
/// was not collected, only its interfaces' (Junos's chassis ID is a base
/// MAC no interface carries), is not contradicted by an unknown chassis.
#[test]
fn a_chassis_id_contradicts_a_name_only_where_the_chassis_mac_is_known() {
    let with_base = device(
        "core",
        "192.0.2.1",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[
                        ("hostname", "CORE"),
                        ("serial", "FAKE0000101"),
                        ("base_mac", "0200.0000.0100"),
                    ],
                )],
            ),
            (
                "interface",
                vec![row(
                    "show_interfaces",
                    &[("name", "GigabitEthernet1/0/1"), ("mac", "0200.0000.0101")],
                )],
            ),
        ],
    );
    let no_base = device(
        "acc",
        "192.0.2.2",
        "juniper_junos",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "ACC"), ("serial", "FAKEJN0102")],
                )],
            ),
            (
                "interface",
                vec![row(
                    "show_interfaces",
                    &[("name", "ge-0/0/0"), ("mac", "02:05:86:00:02:03")],
                )],
            ),
            // A box called CORE whose chassis is not CORE's: another box.
            (
                "neighbor",
                vec![lldp("ge-0/0/1", "CORE", "0200.0000.0900", "Gi1/0/9")],
            ),
        ],
    );
    let seer = device(
        "dist",
        "192.0.2.3",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[
                        ("hostname", "DIST"),
                        ("serial", "FAKE0000103"),
                        ("base_mac", "0200.0000.0300"),
                    ],
                )],
            ),
            (
                "neighbor",
                vec![lldp("Gi1/0/2", "ACC", "02:05:86:00:02:00", "ge-0/0/0")],
            ),
        ],
    );
    let g = build(&[with_base, no_base, seer]);
    let name = |id: &str| g.node(id).map(|n| (n.name.clone(), n.kind)).unwrap();
    let acc = g
        .links
        .iter()
        .find(|l| name(&l.a.node).0 == "DIST" || name(&l.b.node).0 == "DIST")
        .expect("DIST's neighbour is linked");
    let far = if name(&acc.a.node).0 == "DIST" {
        &acc.b
    } else {
        &acc.a
    };
    assert_eq!(
        name(&far.node),
        ("ACC".to_string(), NodeKind::Collected),
        "ACC's chassis is unknown, so its name finds it"
    );
    assert_eq!(far.port.as_deref(), Some("ge-0/0/0"));
    let other = g
        .links
        .iter()
        .find(|l| {
            l.a.port.as_deref() == Some("ge-0/0/1") || l.b.port.as_deref() == Some("ge-0/0/1")
        })
        .expect("ACC's neighbour is linked");
    let far = if other.a.port.as_deref() == Some("ge-0/0/1") {
        &other.b
    } else {
        &other.a
    };
    assert_eq!(
        name(&far.node).1,
        NodeKind::Neighbor,
        "a chassis that is not CORE's is another box called CORE"
    );
}

fn heartbeat(serial: &str, port: &str, state: &str, rx: &str, tx: &str) -> Row {
    let mut r = row(
        "get_system_ha_status",
        &[
            ("kind", "heartbeat"),
            ("member", &format!("{serial} {port}")),
            ("serial", serial),
            ("peer_link", port),
            ("role", state),
        ],
    );
    r.extra.insert("rx_bytes".into(), rx.into());
    r.extra.insert("tx_bytes".into(), tx.into());
    r
}

/// Two FortiGates of one cluster: a heartbeat port whose sent and received
/// bytes mirror the peer's is a link between the two ports, below a
/// neighbour protocol's confidence; a port down on both, or counters that
/// do not mirror, is none. Counters as ntc's 7.0 capture of a 40F pair.
#[test]
fn a_heartbeat_port_whose_counters_mirror_the_peer_s_is_a_link() {
    let rows = || {
        vec![
            heartbeat("FAKEFGT40F001", "lan2", "down", "2289976940", "2334914934"),
            heartbeat("FAKEFGT40F001", "lan3", "up", "2859911090", "4096246721"),
            heartbeat("FAKEFGT40F001", "lan4", "up", "1000000000", "2000000000"),
            heartbeat("FAKEFGT40F002", "lan2", "down", "2334910566", "2289993719"),
            heartbeat("FAKEFGT40F002", "lan3", "up", "4096363031", "2859518832"),
            heartbeat("FAKEFGT40F002", "lan4", "up", "1500000000", "1000000000"),
        ]
    };
    let fgt = |id: &str, serial: &str| {
        device(
            id,
            "192.0.2.1",
            "fortios",
            "firewall",
            vec![
                (
                    "device",
                    vec![row(
                        "get_system_status",
                        &[("hostname", &id.to_uppercase()), ("serial", serial)],
                    )],
                ),
                ("ha_pair", rows()),
            ],
        )
    };
    let g = build(&[fgt("fgt-a", "FAKEFGT40F001"), fgt("fgt-b", "FAKEFGT40F002")]);
    let hb: Vec<&Link> = g
        .links
        .iter()
        .filter(|l| l.kind == LinkKind::Heartbeat)
        .collect();
    assert_eq!(hb.len(), 1, "{hb:#?}");
    assert_eq!(
        (hb[0].a.port.as_deref(), hb[0].b.port.as_deref()),
        (Some("lan3"), Some("lan3"))
    );
    assert!(hb[0].confidence < 0.7);
    assert!(hb[0].evidence[0]
        .note
        .contains("a switch between them would look the same"));
}
