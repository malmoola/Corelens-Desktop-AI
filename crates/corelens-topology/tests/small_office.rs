//! A small office: a firewall whose replies carry no MAC of its own, a
//! switch that names its ports `Port N` and hears each neighbour in two
//! replies, access points on the firewall's controller, a second switch
//! that speaks CDP. Rows are what `collection_db::read_table` returns.
//! Invented names, documentation addresses and locally administered MACs
//! only.

use std::collections::{BTreeMap, BTreeSet};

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
        prompt: String::new(),
        version_text: String::new(),
        tables: t,
    }
}

/// A firewall whose replies carry no MAC of its own unless `base_mac` gives one.
fn firewall(base_mac: Option<&str>, extra: Vec<(&'static str, Vec<Row>)>) -> DeviceIn {
    let mut dev = vec![
        ("hostname", "FW-A"),
        ("model", "FortiGate-40F"),
        ("serial", "FAKEFW000001"),
    ];
    if let Some(m) = base_mac {
        dev.push(("base_mac", m));
    }
    let mut tables = vec![
        ("device", vec![row("get_system_status", &dev)]),
        (
            "interface",
            ["lan", "lan2", "wan1", "wan2"]
                .iter()
                .map(|n| row("get_system_interface", &[("name", n)]))
                .collect(),
        ),
        (
            "ip_address",
            vec![row(
                "get_system_interface",
                &[
                    ("interface", "lan"),
                    ("ip", "192.0.2.1"),
                    ("prefixlen", "24"),
                ],
            )],
        ),
    ];
    tables.extend(extra);
    device("fw", "192.0.2.1", "fortios", "firewall", tables)
}

/// A switch that names its ports `Port N`.
fn switch(neighbors: Vec<Row>, extra: Vec<(&'static str, Vec<Row>)>) -> DeviceIn {
    let mut tables = vec![
        (
            "device",
            vec![row(
                "mca_dump",
                &[
                    ("hostname", "SW-B"),
                    ("base_mac", "02:00:00:00:b0:a8"),
                    ("model", "USW-16-PoE"),
                ],
            )],
        ),
        (
            "interface",
            (1..=8)
                .map(|i| row("mca_dump", &[("name", &format!("Port {i}"))]))
                .collect(),
        ),
        (
            "ip_address",
            vec![row(
                "mca_dump",
                &[
                    ("interface", "eth0"),
                    ("ip", "192.0.2.112"),
                    ("prefixlen", "24"),
                ],
            )],
        ),
        ("neighbor", neighbors),
    ];
    tables.extend(extra);
    device("sw", "192.0.2.112", "unifi", "switch", tables)
}

/// A switch that speaks CDP and LLDP; its eighth port is described as an
/// access point's uplink.
fn catalyst(extra: Vec<(&'static str, Vec<Row>)>) -> DeviceIn {
    let mut tables = vec![
        (
            "device",
            vec![row(
                "show_version",
                &[
                    ("hostname", "SW-C"),
                    ("serial", "FAKE0000C01"),
                    ("base_mac", "0200.0000.c780"),
                ],
            )],
        ),
        (
            "interface",
            (1..=9)
                .map(|i| {
                    row(
                        "show_interfaces",
                        &[
                            ("name", &format!("GigabitEthernet0/{i}")),
                            ("descr", if i == 8 { "AP-desk-uplink" } else { "" }),
                        ],
                    )
                })
                .collect(),
        ),
    ];
    tables.extend(extra);
    device("c1", "192.0.2.7", "cisco_ios", "switch", tables)
}

/// The firewall as the switch hears it on `Port 8`: one reply with its
/// chassis and port, the next with its chassis, port and name.
fn heard_fw() -> Vec<Row> {
    vec![
        row(
            "mca_dump",
            &[
                ("local_if", "Port 8"),
                ("proto", "lldp"),
                ("rem_chassis_id", "02:00:00:00:a0:48"),
                ("rem_port_id", "lan2"),
            ],
        ),
        row(
            "swctrl_lldp_show",
            &[
                ("local_if", "Port 8"),
                ("proto", "lldp"),
                ("rem_chassis_id", "02:00:00:00:a0:48"),
                ("rem_port_id", "lan2"),
                ("rem_sysname", "FW-A.example.net"),
            ],
        ),
    ]
}

/// An access point as the switch's first reply gives it: chassis, port and
/// address, no name.
fn heard_ap_by_address() -> Row {
    row(
        "mca_dump",
        &[
            ("local_if", "Port 2"),
            ("proto", "lldp"),
            ("rem_chassis_id", "02:00:00:00:c0:a2"),
            ("rem_port_id", "02:00:00:00:c0:a0"),
            ("rem_port_descr", "eth1"),
            ("rem_mgmt_ip", "192.0.2.21"),
        ],
    )
}

/// The same access point as the switch's second reply gives it: chassis,
/// port and name, no address.
fn heard_ap_by_name() -> Row {
    row(
        "swctrl_lldp_show",
        &[
            ("local_if", "Port 2"),
            ("proto", "lldp"),
            ("rem_chassis_id", "02:00:00:00:c0:a2"),
            ("rem_port_id", "02:00:00:00:c0:a0"),
            ("rem_sysname", "AP-NORTH"),
        ],
    )
}

fn learned(port: &str, mac: &str) -> Row {
    row(
        "swctrl_mac_show",
        &[
            ("interface", port),
            ("mac", mac),
            ("type", "dynamic"),
            ("vlan", "1"),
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

fn link<'a>(g: &'a Graph, a: &str, b: &str) -> Option<&'a Link> {
    let (a, b) = (&node(g, a).id, &node(g, b).id);
    g.links
        .iter()
        .find(|l| (&l.a.node == a && &l.b.node == b) || (&l.a.node == b && &l.b.node == a))
}

/// The port of `of` on its cable to `other`.
fn port_towards(g: &Graph, of: &str, other: &str) -> Option<String> {
    let l = link(g, of, other)?;
    if l.a.node == node(g, of).id {
        l.a.port.clone()
    } else {
        l.b.port.clone()
    }
}

/// What a graph says, in an order that does not depend on the order its
/// devices and rows arrived in.
fn shape(g: &Graph) -> String {
    let mut nodes: Vec<String> = g
        .nodes
        .iter()
        .map(|n| {
            format!(
                "{} {} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                n.id, n.name, n.kind, n.role, n.model, n.version, n.macs, n.mgmt_ip, n.capabilities
            )
        })
        .collect();
    nodes.sort();
    let mut links: Vec<String> = g
        .links
        .iter()
        .map(|l| {
            let mut ends = [
                format!("{} {:?}", l.a.node, l.a.port),
                format!("{} {:?}", l.b.node, l.b.port),
            ];
            ends.sort();
            format!("{} <-> {} {:?}", ends[0], ends[1], l.kind)
        })
        .collect();
    links.sort();
    let mut hosts: Vec<String> = g
        .endpoints
        .iter()
        .map(|e| format!("{} {} {} {:?}", e.switch, e.port, e.mac, e.ip))
        .collect();
    hosts.sort();
    let mut unplaced: Vec<String> = g.unplaced.iter().map(|u| u.mac.clone()).collect();
    unplaced.sort();
    let mut findings: Vec<String> = g.findings.iter().map(|f| f.kind.clone()).collect();
    findings.sort();
    let mut managed: Vec<String> = g
        .managed
        .iter()
        .map(|m| format!("{} {} {} {:?}", m.controller, m.node, m.kind, m.via))
        .collect();
    managed.sort();
    format!("{nodes:#?}\n{links:#?}\n{hosts:#?}\n{unplaced:#?}\n{findings:#?}\n{managed:#?}")
}

/// Every order of the devices given, built, and the graphs compared: the
/// first graph, after checking the others say the same.
fn build_in_every_order(devices: Vec<DeviceIn>) -> Graph {
    let first = build(&devices);
    let mut turned = devices.clone();
    for _ in 1..devices.len() {
        turned.rotate_left(1);
        assert_eq!(
            shape(&first),
            shape(&build(&turned)),
            "the graph depends on the order of the devices"
        );
    }
    let mut reversed = devices;
    reversed.reverse();
    assert_eq!(
        shape(&first),
        shape(&build(&reversed)),
        "the graph depends on the order of the devices"
    );
    first
}

/// One reply gives the neighbour's chassis and no name, the next its
/// chassis and its name, and the name is a collected device's: the
/// neighbour is that device whichever reply and whichever device comes
/// first, not a node of its own named by the MAC.
#[test]
fn a_neighbour_heard_in_two_replies_is_the_collected_device_it_names() {
    let mut reversed = heard_fw();
    reversed.reverse();
    let mut shapes = BTreeSet::new();
    for rows in [heard_fw(), reversed] {
        let g = build_in_every_order(vec![firewall(None, vec![]), switch(rows, vec![])]);
        assert!(
            !g.nodes.iter().any(|n| n.kind == NodeKind::Neighbor),
            "{:?}",
            g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
        );
        assert_eq!(g.links.len(), 1, "{:#?}", g.links);
        assert_eq!(port_towards(&g, "SW-B", "FW-A").as_deref(), Some("Port 8"));
        assert_eq!(port_towards(&g, "FW-A", "SW-B").as_deref(), Some("lan2"));
        assert!(
            !g.findings
                .iter()
                .any(|f| f.kind == "neighbors_not_collected"),
            "{:#?}",
            g.findings
        );
        shapes.insert(shape(&g));
    }
    assert_eq!(
        shapes.len(),
        1,
        "the graph depends on the order of the rows"
    );
}

/// A neighbour first heard by its chassis and address is one node under
/// the name a later reply, another device's CDP or its controller gives
/// it, whichever comes first.
#[test]
fn a_neighbour_known_by_its_address_takes_the_name_another_row_gives() {
    // The same device's other reply.
    let mut shapes = BTreeSet::new();
    for rows in [
        vec![heard_ap_by_address(), heard_ap_by_name()],
        vec![heard_ap_by_name(), heard_ap_by_address()],
    ] {
        let g = build(&[switch(rows, vec![])]);
        let ap = node(&g, "AP-NORTH");
        assert_eq!(ap.mgmt_ip.as_deref(), Some("192.0.2.21"));
        assert!(ap.macs.contains("02000000c0a2"), "{:?}", ap.macs);
        assert_eq!(
            g.nodes
                .iter()
                .filter(|n| n.kind == NodeKind::Neighbor)
                .count(),
            1
        );
        assert_eq!(
            port_towards(&g, "SW-B", "AP-NORTH").as_deref(),
            Some("Port 2")
        );
        shapes.insert(shape(&g));
    }
    assert_eq!(
        shapes.len(),
        1,
        "the graph depends on the order of the rows"
    );

    // Another device's CDP, which gives the name and the address and no chassis.
    let cdp = catalyst(vec![(
        "neighbor",
        vec![row(
            "show_cdp_neighbors_detail",
            &[
                ("local_if", "GigabitEthernet0/3"),
                ("proto", "cdp"),
                ("rem_sysname", "AP-NORTH"),
                ("rem_mgmt_ip", "192.0.2.21"),
                ("rem_platform", "FortiAP-231G"),
                ("rem_caps", "Switch Host"),
                ("rem_port_id", "eth2"),
            ],
        )],
    )]);
    let g = build_in_every_order(vec![switch(vec![heard_ap_by_address()], vec![]), cdp]);
    let ap = node(&g, "AP-NORTH");
    assert!(ap.macs.contains("02000000c0a2"), "{:?}", ap.macs);
    assert_eq!(ap.model.as_deref(), Some("FortiAP-231G"));
    assert!(link(&g, "SW-B", "AP-NORTH").is_some());
    assert!(link(&g, "SW-C", "AP-NORTH").is_some());
    assert_eq!(
        g.nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Neighbor)
            .count(),
        1,
        "{:?}",
        g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );

    // Its controller's list.
    let controller = firewall(
        None,
        vec![(
            "ap",
            vec![row(
                "get_wireless_controller_wtp_status",
                &[
                    ("ap_name", "AP-NORTH"),
                    ("ap_ip", "192.0.2.21"),
                    ("ap_mac", "02:00:00:00:c0:a0"),
                ],
            )],
        )],
    );
    let g = build_in_every_order(vec![
        switch(vec![heard_ap_by_address()], vec![]),
        controller,
    ]);
    let ap = node(&g, "AP-NORTH");
    assert_eq!(ap.role.as_deref(), Some("ap"));
    assert!(link(&g, "SW-B", "AP-NORTH").is_some());
    assert_eq!(
        g.nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Neighbor)
            .count(),
        1,
        "{:?}",
        g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
}

/// What rows disagree on is lent to no row: a chassis two rows name
/// differently stays one node, a name two chassis carry gives a collected
/// device neither chassis, and a name another row lends is still refused
/// by a device whose own chassis is another.
#[test]
fn rows_that_disagree_lend_nothing() {
    let two_names = vec![
        heard_ap_by_address(),
        heard_ap_by_name(),
        row(
            "swctrl_lldp_show",
            &[
                ("local_if", "Port 3"),
                ("proto", "lldp"),
                ("rem_chassis_id", "02:00:00:00:c0:a2"),
                ("rem_sysname", "AP-SOUTH"),
            ],
        ),
    ];
    let g = build(&[switch(two_names, vec![])]);
    assert_eq!(
        g.nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Neighbor)
            .count(),
        1,
        "{:?}",
        g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );

    let two_chassis = |first: &str, second: &str| {
        vec![
            row(
                "swctrl_lldp_show",
                &[
                    ("local_if", "Port 7"),
                    ("proto", "lldp"),
                    ("rem_chassis_id", first),
                    ("rem_sysname", "FW-A"),
                ],
            ),
            row(
                "swctrl_lldp_show",
                &[
                    ("local_if", "Port 8"),
                    ("proto", "lldp"),
                    ("rem_chassis_id", second),
                    ("rem_sysname", "FW-A"),
                ],
            ),
        ]
    };
    for rows in [
        two_chassis("02:00:00:00:a0:48", "02:00:00:00:a9:99"),
        two_chassis("02:00:00:00:a9:99", "02:00:00:00:a0:48"),
    ] {
        let g = build_in_every_order(vec![firewall(None, vec![]), switch(rows, vec![])]);
        assert!(
            node(&g, "FW-A").macs.is_empty(),
            "{:?}",
            node(&g, "FW-A").macs
        );
    }

    // The firewall's own chassis is known and is another: the neighbour
    // that carries its name is another box, in the reply that names it and
    // in the reply that does not.
    let g = build_in_every_order(vec![
        firewall(Some("02:00:00:00:a0:01"), vec![]),
        switch(heard_fw(), vec![]),
    ]);
    let named: Vec<&Node> = g
        .nodes
        .iter()
        .filter(|n| identity::name_key(&n.name) == "fw-a")
        .collect();
    assert_eq!(named.len(), 2, "{:?}", g.nodes);
    let stub = named
        .iter()
        .find(|n| n.kind == NodeKind::Neighbor)
        .expect("the neighbour is a node of its own");
    assert!(stub.macs.contains("02000000a048"));
    assert_eq!(g.links.len(), 1);
    assert!(g
        .links
        .iter()
        .all(|l| l.a.node == stub.id || l.b.node == stub.id));
}

/// `Port 3` is one port: what is learned there is on `Port 3`, a port that
/// leads to a collected device places nothing on the switch, and no crowd
/// is found on a port called `Port`.
#[test]
fn a_port_name_with_a_space_is_one_port() {
    let g = build(&[
        firewall(Some("02:00:00:00:a0:48"), vec![]),
        switch(
            heard_fw(),
            vec![(
                "mac_table",
                vec![
                    learned("Port 3", "02:00:00:00:e0:03"),
                    learned("Port 5", "02:00:00:00:e0:05"),
                    learned("Port 6", "02:00:00:00:e0:06"),
                    learned("Port 8", "02:00:00:00:e0:08"),
                ],
            )],
        ),
    ]);
    let sw = &node(&g, "SW-B").id;
    let mut on: Vec<(&str, &str)> = g
        .endpoints
        .iter()
        .filter(|e| &e.switch == sw)
        .map(|e| (e.port.as_str(), e.mac.as_str()))
        .collect();
    on.sort();
    assert_eq!(
        on,
        vec![
            ("Port 3", "02000000e003"),
            ("Port 5", "02000000e005"),
            ("Port 6", "02000000e006")
        ]
    );
    assert!(
        !g.nodes.iter().any(|n| n.kind == NodeKind::UnknownSwitch),
        "{:?}",
        g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
}

/// Two switches that speak no neighbour protocol and name their ports
/// `Port N`: the cable their forwarding tables give is between the ports
/// that learned each other, not between two ports called `Port`.
#[test]
fn forwarding_tables_cable_ports_whose_names_have_a_space() {
    let other = device(
        "sw2",
        "192.0.2.113",
        "unifi",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "mca_dump",
                    &[("hostname", "SW-D"), ("base_mac", "02:00:00:00:d0:a8")],
                )],
            ),
            (
                "interface",
                (1..=8)
                    .map(|i| row("mca_dump", &[("name", &format!("Port {i}"))]))
                    .collect(),
            ),
            (
                "mac_table",
                vec![
                    learned("Port 2", "02:00:00:00:b0:a8"),
                    learned("Port 5", "02:00:00:00:e0:15"),
                ],
            ),
        ],
    );
    let g = build_in_every_order(vec![
        switch(
            vec![],
            vec![(
                "mac_table",
                vec![
                    learned("Port 1", "02:00:00:00:d0:a8"),
                    learned("Port 1", "02:00:00:00:e0:15"),
                    learned("Port 4", "02:00:00:00:e0:14"),
                ],
            )],
        ),
        other,
    ]);
    assert_eq!(port_towards(&g, "SW-B", "SW-D").as_deref(), Some("Port 1"));
    assert_eq!(port_towards(&g, "SW-D", "SW-B").as_deref(), Some("Port 2"));
}

/// A switch that writes a port in full (`Ten-GigabitEthernet1/0/1`) in
/// its interface table and to LLDP, and short (`XGE1/0/1`) in its
/// forwarding table. It hears `far` on `port`, learns `far`'s chassis
/// there, and learns `learned` besides.
fn comware_switch(
    id: &str,
    name: &str,
    host: &str,
    (port, short): (&str, &str),
    far: (&str, &str, &str, &str),
    learned: Vec<Row>,
) -> DeviceIn {
    let (far_name, far_chassis, far_host, far_port) = far;
    let mut macs = vec![row(
        "display_mac_address",
        &[
            ("interface", short),
            ("mac", far_chassis),
            ("type", "Learned"),
            ("vlan", "99"),
        ],
    )];
    macs.extend(learned);
    device(
        id,
        host,
        "hpe_comware",
        "switch",
        vec![
            (
                "device",
                vec![row("display_device_manuinfo", &[("hostname", name)])],
            ),
            (
                "interface",
                vec![
                    row("display_interface_brief", &[("name", port)]),
                    row(
                        "display_interface_brief",
                        &[("name", "GigabitEthernet1/0/1")],
                    ),
                ],
            ),
            (
                "neighbor",
                vec![row(
                    "display_lldp_neighbor_information_verbose",
                    &[
                        ("proto", "lldp"),
                        ("local_if", port),
                        ("rem_chassis_id", far_chassis),
                        ("rem_mgmt_ip", far_host),
                        ("rem_port_id", far_port),
                        ("rem_sysname", far_name),
                    ],
                )],
            ),
            ("mac_table", macs),
        ],
    )
}

/// Two switches whose replies carry no MAC of their own take the chassis
/// each hears of the other, and their forwarding tables then name the
/// cable too, by the short form of the ports LLDP wrote in full: the
/// tables agree with the cable LLDP drew, and draw no second one.
#[test]
fn a_forwarding_table_s_short_port_name_is_the_port_a_neighbour_named() {
    let comware = |id: &str,
                   name: &str,
                   host: &str,
                   port: &str,
                   short: &str,
                   far: (&str, &str, &str, &str)| {
        comware_switch(id, name, host, (port, short), far, vec![])
    };
    let g = build_in_every_order(vec![
        comware(
            "core",
            "CW-CORE",
            "192.0.2.31",
            "Ten-GigabitEthernet1/0/1",
            "XGE1/0/1",
            (
                "CW-ACC",
                "0200-0000-ac02",
                "192.0.2.32",
                "Ten-GigabitEthernet1/0/49",
            ),
        ),
        comware(
            "acc",
            "CW-ACC",
            "192.0.2.32",
            "Ten-GigabitEthernet1/0/49",
            "XGE1/0/49",
            (
                "CW-CORE",
                "0200-0000-c001",
                "192.0.2.31",
                "Ten-GigabitEthernet1/0/1",
            ),
        ),
    ]);
    assert!(node(&g, "CW-CORE").macs.contains("02000000c001"));
    assert!(node(&g, "CW-ACC").macs.contains("02000000ac02"));
    assert_eq!(g.links.len(), 1, "{:#?}", g.links);
    assert_eq!(g.links[0].kind, LinkKind::Lldp);
    assert!(
        g.links[0]
            .evidence
            .iter()
            .any(|e| e.note.starts_with("Forwarding tables")),
        "{:#?}",
        g.links[0].evidence
    );
    assert!(g.endpoints.is_empty(), "{:?}", g.endpoints);
}

/// A firewall whose own replies carry no MAC is known by the chassis its
/// neighbour hears under its name: its MAC in the neighbour's forwarding
/// table is the firewall, not a host.
#[test]
fn a_device_with_no_mac_of_its_own_takes_the_chassis_its_neighbour_hears() {
    let g = build_in_every_order(vec![
        firewall(None, vec![]),
        switch(
            vec![heard_fw().remove(1)],
            vec![("mac_table", vec![learned("Port 8", "02:00:00:00:a0:48")])],
        ),
    ]);
    assert!(
        node(&g, "FW-A").macs.contains("02000000a048"),
        "{:?}",
        node(&g, "FW-A").macs
    );
    assert!(g.endpoints.is_empty(), "{:?}", g.endpoints);
    assert!(g.unplaced.is_empty(), "{:?}", g.unplaced);
}

/// An access point that tells CDP it is a `Switch Host` carries the network
/// on: what the switch learns on its port is behind the access point.
#[test]
fn what_is_learned_towards_an_access_point_is_behind_it() {
    let g = build(&[catalyst(vec![
        (
            "neighbor",
            vec![row(
                "show_cdp_neighbors_detail",
                &[
                    ("local_if", "GigabitEthernet0/8"),
                    ("proto", "cdp"),
                    ("rem_sysname", "AP-SOUTH"),
                    ("rem_mgmt_ip", "192.0.2.53"),
                    ("rem_platform", "FortiAP-231G"),
                    ("rem_caps", "Switch Host"),
                    ("rem_port_id", "eth1"),
                ],
            )],
        ),
        (
            "mac_table",
            vec![row(
                "show_mac_address_table",
                &[
                    ("interface", "Gi0/8"),
                    ("mac", "0200.0000.e801"),
                    ("type", "DYNAMIC"),
                    ("vlan", "210"),
                ],
            )],
        ),
    ])]);
    let e = g
        .endpoints
        .iter()
        .find(|e| e.mac == "02000000e801")
        .expect("placed");
    assert_eq!(e.switch, node(&g, "AP-SOUTH").id);
}

/// A neighbour's system description is a model and a version, not a model.
#[test]
fn a_placeholder_s_model_is_not_its_system_description() {
    let g = build(&[catalyst(vec![(
        "neighbor",
        vec![
            row(
                "show_lldp_neighbors_detail",
                &[
                    ("local_if", "Gi0/9"),
                    ("proto", "lldp"),
                    ("rem_sysname", "FSW-D"),
                    ("rem_chassis_id", "0200.0000.d04b"),
                    (
                        "rem_platform",
                        "FortiSwitch-124F v7.4.3,build0830,240305 (GA)",
                    ),
                    ("rem_caps", "B,R"),
                    ("rem_port_id", "port8"),
                ],
            ),
            row(
                "show_lldp_neighbors_detail",
                &[
                    ("local_if", "Gi0/2"),
                    ("proto", "lldp"),
                    ("rem_sysname", "SW-E"),
                    ("rem_chassis_id", "0200.0000.e080"),
                    (
                        "rem_platform",
                        "Cisco IOS Software, C3560CX Software (C3560CX-UNIVERSALK9-M), Version 15.2(7)E4, RELEASE SOFTWARE (fc2)",
                    ),
                    ("rem_caps", "B"),
                    ("rem_port_id", "Gi0/1"),
                ],
            ),
            row(
                "show_cdp_neighbors_detail",
                &[
                    ("local_if", "Gi0/4"),
                    ("proto", "cdp"),
                    ("rem_sysname", "SW-F"),
                    ("rem_mgmt_ip", "192.0.2.9"),
                    ("rem_platform", "cisco WS-C2960X-24TS-L"),
                    ("rem_port_id", "GigabitEthernet1/0/1"),
                ],
            ),
        ],
    )])]);
    let n = node(&g, "FSW-D");
    assert_eq!(n.model.as_deref(), Some("FortiSwitch-124F"));
    assert_eq!(n.version.as_deref(), Some("v7.4.3,build0830,240305 (GA)"));
    let n = node(&g, "SW-E");
    assert_eq!(n.version.as_deref(), Some("15.2(7)E4"));
    assert_eq!(n.model.as_deref(), Some("C3560CX"));
    // A platform that is a model already is left as it is.
    let n = node(&g, "SW-F");
    assert_eq!(n.model.as_deref(), Some("cisco WS-C2960X-24TS-L"));
    assert_eq!(n.version, None);
    // The review screen is handed the model and the version apart.
    let v = crawl_view::view(&g);
    let shown = v
        .not_visited
        .iter()
        .find(|n| n.device_id == "FSW-D")
        .expect("listed");
    assert_eq!(shown.platform.as_deref(), Some("FortiSwitch-124F"));
    assert_eq!(
        shown.version.as_deref(),
        Some("v7.4.3,build0830,240305 (GA)")
    );
}

/// A host that sends LLDP with a word for its chassis and its MAC for its
/// port is known by that MAC: it takes its address from ARP and is not
/// listed as an endpoint behind itself. Heard on two ports under one
/// word, it is still one node.
#[test]
fn a_host_that_names_its_port_by_its_mac_is_known_by_it() {
    let heard = |local: &str, port_mac: &str| {
        row(
            "show_lldp_neighbors_detail",
            &[
                ("local_if", local),
                ("proto", "lldp"),
                ("rem_chassis_id", "DESK-7"),
                ("rem_port_id", port_mac),
            ],
        )
    };
    let learned_on = |port: &str, mac: &str| {
        row(
            "show_mac_address_table",
            &[
                ("interface", port),
                ("mac", mac),
                ("type", "DYNAMIC"),
                ("vlan", "1"),
            ],
        )
    };
    let mut shapes = BTreeSet::new();
    for neighbors in [
        vec![
            heard("Gi0/7", "0200.0000.d0ae"),
            heard("Gi0/6", "0200.0000.d0af"),
        ],
        vec![
            heard("Gi0/6", "0200.0000.d0af"),
            heard("Gi0/7", "0200.0000.d0ae"),
        ],
    ] {
        let g = build(&[catalyst(vec![
            ("neighbor", neighbors),
            (
                "mac_table",
                vec![
                    learned_on("Gi0/7", "0200.0000.d0ae"),
                    learned_on("Gi0/6", "0200.0000.d0af"),
                ],
            ),
            (
                "arp",
                vec![row(
                    "show_ip_arp",
                    &[
                        ("ip", "192.0.2.129"),
                        ("mac", "0200.0000.d0ae"),
                        ("interface", "Vlan1"),
                    ],
                )],
            ),
        ])]);
        assert_eq!(
            g.nodes
                .iter()
                .filter(|n| n.kind == NodeKind::Neighbor)
                .count(),
            1,
            "{:?}",
            g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
        );
        let n = node(&g, "DESK-7");
        assert!(
            n.macs.contains("02000000d0ae") && n.macs.contains("02000000d0af"),
            "{:?}",
            n.macs
        );
        assert_eq!(n.mgmt_ip.as_deref(), Some("192.0.2.129"));
        assert_eq!(g.links.len(), 2, "{:#?}", g.links);
        assert!(g.endpoints.is_empty(), "{:?}", g.endpoints);
        assert!(g.unplaced.is_empty(), "{:?}", g.unplaced);
        shapes.insert(shape(&g));
    }
    assert_eq!(
        shapes.len(),
        1,
        "the graph depends on the order of the rows"
    );
}

/// A MAC a switch learns only on its port towards a collected firewall, and
/// that the firewall's ARP table holds, is on the firewall's interface; one
/// the firewall does not know stays unplaced.
#[test]
fn a_host_learned_only_towards_the_firewall_is_on_the_firewall_s_interface() {
    let fw = firewall(
        Some("02:00:00:00:a0:48"),
        vec![(
            "arp",
            vec![row(
                "get_system_arp",
                &[
                    ("ip", "192.0.2.50"),
                    ("mac", "02:00:00:00:e0:50"),
                    ("interface", "lan"),
                ],
            )],
        )],
    );
    let g = build_in_every_order(vec![
        fw,
        switch(
            heard_fw(),
            vec![(
                "mac_table",
                vec![
                    learned("Port 8", "02:00:00:00:e0:50"),
                    learned("Port 8", "02:00:00:00:e0:51"),
                ],
            )],
        ),
    ]);
    let e = g
        .endpoints
        .iter()
        .find(|e| e.mac == "02000000e050")
        .expect("placed");
    assert_eq!(
        (e.switch.as_str(), e.port.as_str(), e.ip.as_deref()),
        (node(&g, "FW-A").id.as_str(), "lan", Some("192.0.2.50"))
    );
    assert_eq!(g.endpoints.len(), 1, "{:?}", g.endpoints);
    assert_eq!(
        g.unplaced
            .iter()
            .map(|u| u.mac.as_str())
            .collect::<Vec<_>>(),
        vec!["02000000e051"]
    );
}

/// A firewall's ARP table holds its gateways as well as its hosts: a
/// virtual router's MAC and the next hop of one of its routes are the way
/// out, not hosts behind it.
#[test]
fn a_gateway_in_an_arp_table_is_no_host() {
    let arp = |ip: &str, mac: &str, iface: &str| {
        row(
            "get_system_arp",
            &[("ip", ip), ("mac", mac), ("interface", iface)],
        )
    };
    let fw = firewall(
        None,
        vec![
            (
                "arp",
                vec![
                    arp("198.51.100.1", "00:00:5e:00:01:6b", "wan2"),
                    arp("203.0.113.1", "02:00:00:00:99:01", "wan1"),
                    arp("192.0.2.60", "02:00:00:00:e0:60", "lan"),
                ],
            ),
            (
                "route",
                vec![row(
                    "get_router_info_routing_table_all",
                    &[
                        ("prefix", "0.0.0.0/0"),
                        ("next_hop", "203.0.113.1"),
                        ("interface", "wan1"),
                        ("proto", "S"),
                    ],
                )],
            ),
        ],
    );
    let g = build(&[fw]);
    assert_eq!(
        g.endpoints
            .iter()
            .map(|e| (e.port.as_str(), e.mac.as_str()))
            .collect::<Vec<_>>(),
        vec![("lan", "02000000e060")],
        "{:?}",
        g.endpoints
    );
}

/// The view says which way is out, as a crawl does: the next hop of the
/// default route of the global table, the preferred one of several.
#[test]
fn the_view_carries_the_default_route_s_next_hop() {
    let route = |cols: &[(&str, &str)]| row("get_router_info_routing_table_all", cols);
    let fw = firewall(
        None,
        vec![(
            "route",
            vec![
                route(&[
                    ("vrf", "BLUE"),
                    ("prefix", "0.0.0.0/0"),
                    ("next_hop", "192.0.2.99"),
                    ("proto", "S"),
                    ("ad", "1"),
                ]),
                route(&[
                    ("prefix", "0.0.0.0/0"),
                    ("next_hop", "198.51.100.1"),
                    ("interface", "wan2"),
                    ("proto", "S"),
                    ("ad", "10"),
                ]),
                route(&[
                    ("prefix", "0.0.0.0/0"),
                    ("next_hop", "203.0.113.1, 203.0.113.2"),
                    ("interface", "wan1"),
                    ("proto", "S"),
                    ("ad", "5"),
                ]),
                route(&[
                    ("prefix", "192.0.2.0/24"),
                    ("interface", "lan"),
                    ("proto", "C"),
                ]),
            ],
        )],
    );
    let v = crawl_view::view(&build(&[fw, switch(vec![], vec![])]));
    let of = |name: &str| {
        v.devices
            .iter()
            .find(|d| d.hostname == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .default_next_hop
            .clone()
    };
    assert_eq!(of("FW-A").as_deref(), Some("203.0.113.1"));
    assert_eq!(of("SW-B"), None);
}

/// The switch port a controller's access point reports is looked up among
/// that switch's own ports: by the port ID where the access point gives a
/// usable one, by the description as a name, then as the description some
/// port carries.
#[test]
fn an_access_point_s_switch_port_is_one_of_the_switch_s_ports() {
    let controller = |sw: &str, chassis: &str, port: &[(&str, &str)]| {
        let mut cols = vec![
            ("ap_name", "AP-SOUTH"),
            ("ap_ip", "192.0.2.53"),
            ("ap_mac", "02:00:00:00:c5:a0"),
            ("local_port", "eth1"),
            ("nbr_switch", sw),
            ("nbr_chassis", chassis),
        ];
        cols.extend_from_slice(port);
        firewall(
            None,
            vec![("ap", vec![row("get_wireless_controller_wtp_status", &cols)])],
        )
    };
    let on_catalyst = |port: &[(&str, &str)]| {
        let g = build_in_every_order(vec![
            controller("SW-C.example.net", "02:00:00:00:c7:80", port),
            catalyst(vec![]),
        ]);
        port_towards(&g, "SW-C", "AP-SOUTH")
    };
    // The port ID is the port's name; the description is free text.
    assert_eq!(
        on_catalyst(&[("nbr_port_id", "Gi0/8"), ("nbr_port", "to the desk")]).as_deref(),
        Some("GigabitEthernet0/8")
    );
    // No usable port ID: the description is a port's name,
    assert_eq!(
        on_catalyst(&[("nbr_port", "Gi0/8")]).as_deref(),
        Some("GigabitEthernet0/8")
    );
    // or the description one port carries.
    assert_eq!(
        on_catalyst(&[("nbr_port", "AP-desk-uplink")]).as_deref(),
        Some("GigabitEthernet0/8")
    );
    // A port ID that names no port of the switch gives way to the description.
    assert_eq!(
        on_catalyst(&[("nbr_port_id", "Port"), ("nbr_port", "AP-desk-uplink")]).as_deref(),
        Some("GigabitEthernet0/8")
    );
    // A switch that sends the bare word as every port's ID and the port's
    // name as its description.
    let g = build_in_every_order(vec![
        controller(
            "SW-B",
            "02:00:00:00:b0:a8",
            &[("nbr_port_id", "Port"), ("nbr_port", "Port 3")],
        ),
        switch(vec![], vec![]),
    ]);
    assert_eq!(
        port_towards(&g, "SW-B", "AP-SOUTH").as_deref(),
        Some("Port 3")
    );
    // A switch nobody collected has no ports to look among: the port ID is
    // its port, not the description.
    let g = build(&[controller(
        "SW-C.example.net",
        "02:00:00:00:c7:80",
        &[("nbr_port_id", "Gi0/8"), ("nbr_port", "AP-desk-uplink")],
    )]);
    let sw = g
        .nodes
        .iter()
        .find(|n| identity::name_key(&n.name) == "sw-c")
        .expect("the switch is drawn");
    let l = g
        .links
        .iter()
        .find(|l| l.a.node == sw.id || l.b.node == sw.id)
        .expect("the cable is drawn");
    let end = if l.a.node == sw.id { &l.a } else { &l.b };
    assert_eq!(end.port.as_deref(), Some("GigabitEthernet0/8"));
}

/// A switch nobody collected, described by an access point's own LLDP as
/// its controller reports it, shows a model and a version apart as any
/// other neighbour does: where the access point's row is the first to
/// name the switch, and where a switch's LLDP that carried no description
/// had named it already. A controller that cuts a long description off in
/// the middle of its version clause leaves a model and no version.
#[test]
fn a_switch_an_access_point_describes_shows_its_model() {
    let controller = |described: &str| {
        firewall(
            None,
            vec![(
                "ap",
                vec![row(
                    "get_wireless_controller_wtp_status",
                    &[
                        ("ap_name", "AP-SOUTH"),
                        ("ap_ip", "192.0.2.53"),
                        ("ap_mac", "02:00:00:00:c5:a0"),
                        ("local_port", "eth1"),
                        ("nbr_switch", "SW-C.example.net"),
                        ("nbr_chassis", "02:00:00:00:c7:80"),
                        ("nbr_port_id", "Gi0/8"),
                        ("nbr_platform", described),
                    ],
                )],
            )],
        )
    };
    let described = |g: &Graph| -> Node {
        g.nodes
            .iter()
            .find(|n| identity::name_key(&n.name) == "sw-c")
            .expect("the switch is drawn")
            .clone()
    };
    let g = build(&[controller("FortiSwitch-124F v7.4.3,build0830,240305 (GA)")]);
    let n = described(&g);
    assert_eq!(n.model.as_deref(), Some("FortiSwitch-124F"));
    assert_eq!(n.version.as_deref(), Some("v7.4.3,build0830,240305 (GA)"));
    // The switch is a node already, from an LLDP row with no description.
    let heard = switch(
        vec![row(
            "swctrl_lldp_show",
            &[
                ("local_if", "Port 4"),
                ("proto", "lldp"),
                ("rem_chassis_id", "02:00:00:00:c7:80"),
                ("rem_sysname", "SW-C.example.net"),
                ("rem_port_id", "Gi0/1"),
            ],
        )],
        vec![],
    );
    let cut_off = "Cisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M), V";
    let g = build_in_every_order(vec![controller(cut_off), heard]);
    let n = described(&g);
    assert_eq!(n.model.as_deref(), Some("C2960CX"));
    assert_eq!(n.version, None);
    assert_eq!(n.platform.as_deref(), Some(cut_off));
}

/// What the findings say reads as the network is: a neighbour by its name
/// with its address beside it, a MAC as it is written, and the table an
/// address came from by what it is.
#[test]
fn findings_name_devices_and_tables_as_they_are() {
    // The access point is heard by the switch with no name, and through
    // it by the second switch's CDP, which names it.
    let through = catalyst(vec![(
        "neighbor",
        vec![
            row(
                "show_lldp_neighbors_detail",
                &[
                    ("local_if", "Gi0/1"),
                    ("proto", "lldp"),
                    ("rem_sysname", "SW-B"),
                    ("rem_chassis_id", "0200.0000.b0a8"),
                    ("rem_mgmt_ip", "192.0.2.112"),
                    ("rem_port_id", "Port"),
                    ("rem_port_descr", "Port 4"),
                ],
            ),
            row(
                "show_cdp_neighbors_detail",
                &[
                    ("local_if", "GigabitEthernet0/1"),
                    ("proto", "cdp"),
                    ("rem_sysname", "AP-NORTH"),
                    ("rem_mgmt_ip", "192.0.2.21"),
                    ("rem_platform", "FortiAP-231G"),
                    ("rem_caps", "Switch Host"),
                    ("rem_port_id", "eth1"),
                ],
            ),
        ],
    )]);
    // A switch that advertised no address, which the first switch's
    // forwarding table lists with one: the one reply is both its MAC
    // table and the addresses it knows.
    let silent = row(
        "swctrl_lldp_show",
        &[
            ("local_if", "Port 5"),
            ("proto", "lldp"),
            ("rem_chassis_id", "02:00:00:00:d0:4b"),
            ("rem_port_id", "port8"),
            ("rem_sysname", "FSW-D"),
        ],
    );
    let listed = row(
        "swctrl_mac_show",
        &[
            ("interface", "Port 5"),
            ("ip", "192.0.2.203"),
            ("mac", "02:00:00:00:d0:4b"),
        ],
    );
    let g = build_in_every_order(vec![
        switch(
            vec![heard_ap_by_address(), silent],
            vec![("mac_table", vec![listed.clone()]), ("arp", vec![listed])],
        ),
        through,
    ]);
    let heard_through = g
        .findings
        .iter()
        .find(|f| f.kind == "cdp_through_switch")
        .expect("reported");
    assert!(
        heard_through.note.contains("names AP-NORTH")
            && heard_through.note.contains("AP-NORTH is heard through it"),
        "{}",
        heard_through.note
    );
    let not_collected = g
        .findings
        .iter()
        .find(|f| f.kind == "neighbors_not_collected")
        .expect("reported");
    assert!(
        not_collected.note.contains("AP-NORTH (192.0.2.21)")
            && not_collected.note.contains("FSW-D (192.0.2.203)"),
        "{}",
        not_collected.note
    );
    let from = g
        .arp_addresses
        .get(&node(&g, "FSW-D").id)
        .expect("its address came from a table");
    assert!(
        from.note.contains("the MAC table of SW-B")
            && from.note.contains("02:00:00:00:d0:4b")
            && !from.note.contains("ARP table"),
        "{}",
        from.note
    );
}

/// A switch answers on a second MAC of its own that none of its
/// interfaces is listed with, and the switch upstream learns that MAC on
/// the port facing it: it is the switch, not a host nobody could place.
#[test]
fn a_switch_s_second_mac_is_the_switch_and_no_unplaced_host() {
    let mut sw = switch(
        vec![row(
            "swctrl_lldp_show",
            &[
                ("local_if", "Port 4"),
                ("proto", "lldp"),
                ("rem_chassis_id", "02:00:00:00:c7:80"),
                ("rem_sysname", "SW-C"),
                ("rem_port_id", "Gi0/1"),
            ],
        )],
        vec![],
    );
    sw.tables.get_mut("device").unwrap()[0]
        .extra
        .insert("service_mac".into(), "02:00:00:00:b0:a9".into());
    let upstream = catalyst(vec![
        (
            "neighbor",
            vec![row(
                "show_lldp_neighbors_detail",
                &[
                    ("local_if", "Gi0/1"),
                    ("proto", "lldp"),
                    ("rem_chassis_id", "0200.0000.b0a8"),
                    ("rem_sysname", "SW-B"),
                    ("rem_port_id", "Port"),
                    ("rem_port_descr", "Port 4"),
                ],
            )],
        ),
        (
            "mac_table",
            vec![row(
                "show_mac_address_table",
                &[
                    ("interface", "Gi0/1"),
                    ("mac", "0200.0000.b0a9"),
                    ("type", "DYNAMIC"),
                    ("vlan", "1"),
                ],
            )],
        ),
    ]);
    let g = build_in_every_order(vec![sw, upstream]);
    assert!(node(&g, "SW-B").macs.contains("02000000b0a9"));
    assert!(g.unplaced.is_empty(), "{:?}", g.unplaced);
    assert!(g.endpoints.is_empty(), "{:?}", g.endpoints);
    assert_eq!(g.links.len(), 1, "{:#?}", g.links);
    // Two switches that carry the same second MAC are still two.
    let twin = |id: &str, host: &str, name: &str, base: &str| {
        let mut d = device(
            id,
            host,
            "unifi",
            "switch",
            vec![(
                "device",
                vec![row("mca_dump", &[("hostname", name), ("base_mac", base)])],
            )],
        );
        d.tables.get_mut("device").unwrap()[0]
            .extra
            .insert("service_mac".into(), "02:00:00:00:aa:01".into());
        d
    };
    let g = build(&[
        twin("t1", "192.0.2.41", "SW-T1", "02:00:00:00:41:00"),
        twin("t2", "192.0.2.42", "SW-T2", "02:00:00:00:42:00"),
    ]);
    assert_eq!(g.nodes.len(), 2, "{:#?}", g.nodes);
}

/// One device answers twice about one neighbour, and neither reply is
/// whole: one has the chassis and the far port, the next the name and the
/// far port. It is one neighbour, one node and one cable, whichever reply
/// comes first and whether or not the neighbour was collected: never two
/// boxes behind one port.
#[test]
fn a_neighbour_one_device_hears_twice_is_one_neighbour() {
    let by_chassis = row(
        "mca_dump",
        &[
            ("local_if", "Port 8"),
            ("proto", "lldp"),
            ("rem_chassis_id", "02:00:00:00:a0:48"),
            ("rem_port_id", "lan2"),
        ],
    );
    let by_name = row(
        "swctrl_lldp_show",
        &[
            ("local_if", "Port 8"),
            ("proto", "lldp"),
            ("rem_port_id", "lan2"),
            ("rem_sysname", "FW-A.example.net"),
        ],
    );
    for rows in [
        vec![by_chassis.clone(), by_name.clone()],
        vec![by_name.clone(), by_chassis.clone()],
    ] {
        // Nobody collected it: one placeholder under its name, with its chassis.
        let g = build(&[switch(rows.clone(), vec![])]);
        let others: Vec<&Node> = g
            .nodes
            .iter()
            .filter(|n| n.kind != NodeKind::Collected)
            .collect();
        assert_eq!(others.len(), 1, "{:#?}", g.nodes);
        assert_eq!(others[0].name, "FW-A.example.net");
        assert!(others[0].macs.contains("02000000a048"));
        assert_eq!(g.links.len(), 1, "{:#?}", g.links);
        assert_eq!(
            port_towards(&g, "FW-A.example.net", "SW-B").as_deref(),
            Some("lan2")
        );
        // It was collected: the two replies are the firewall.
        let g = build_in_every_order(vec![firewall(None, vec![]), switch(rows, vec![])]);
        assert_eq!(g.nodes.len(), 2, "{:#?}", g.nodes);
        assert_eq!(g.links.len(), 1, "{:#?}", g.links);
        assert_eq!(port_towards(&g, "SW-B", "FW-A").as_deref(), Some("Port 8"));
        assert_eq!(port_towards(&g, "FW-A", "SW-B").as_deref(), Some("lan2"));
        assert!(node(&g, "FW-A").macs.contains("02000000a048"));
    }
    // One port spelled two ways and one name with and without its domain,
    // where only one reply has the chassis: one neighbour still.
    let c = catalyst(vec![(
        "neighbor",
        vec![
            row(
                "show_cdp_neighbors_detail",
                &[
                    ("local_if", "GigabitEthernet0/3"),
                    ("proto", "cdp"),
                    ("rem_sysname", "SW-G.example.net"),
                    ("rem_mgmt_ip", "192.0.2.77"),
                    ("rem_port_id", "GigabitEthernet0/24"),
                ],
            ),
            row(
                "show_lldp_neighbors_detail",
                &[
                    ("local_if", "Gi0/3"),
                    ("proto", "lldp"),
                    ("rem_sysname", "SW-G"),
                    ("rem_chassis_id", "0200.0000.7700"),
                    ("rem_port_id", "Gi0/24"),
                ],
            ),
        ],
    )]);
    let g = build(&[c]);
    assert_eq!(g.nodes.len(), 2, "{:#?}", g.nodes);
    assert_eq!(g.links.len(), 1, "{:#?}", g.links);
    // Two names on one port with no chassis between them stay two boxes.
    let two = switch(
        vec![
            row(
                "swctrl_lldp_show",
                &[
                    ("local_if", "Port 6"),
                    ("proto", "lldp"),
                    ("rem_port_id", "eth0"),
                    ("rem_sysname", "HOST-A"),
                ],
            ),
            row(
                "swctrl_lldp_show",
                &[
                    ("local_if", "Port 6"),
                    ("proto", "lldp"),
                    ("rem_port_id", "eth0"),
                    ("rem_sysname", "HOST-B"),
                ],
            ),
        ],
        vec![],
    );
    let g = build(&[two]);
    assert!(g.nodes.iter().any(|n| n.name == "HOST-A"));
    assert!(g.nodes.iter().any(|n| n.name == "HOST-B"));
}

/// A firewall lists the switch it manages and names no port of it, with
/// or without the interface the management runs over: that is a relation
/// between the two and no cable. A crawl hands the same over as what the
/// device manages, never among its neighbours.
#[test]
fn a_switch_a_firewall_manages_with_no_port_named_is_a_relation_and_no_cable() {
    use corelens_discover::types::Protocol;
    let listed = |over: Option<&str>, address: Option<&str>| {
        let mut cols = vec![("proto", "fortilink"), ("rem_sysname", "FSWFAKE0000001")];
        if let Some(a) = address {
            cols.push(("rem_mgmt_ip", a));
        }
        if let Some(i) = over {
            cols.push(("local_if", i));
        }
        row("execute_switch_controller_get_conn_status", &cols)
    };
    for over in [None, Some("fortilink")] {
        let g = build(&[firewall(
            None,
            vec![("neighbor", vec![listed(over, Some("192.0.2.203"))])],
        )]);
        assert!(g.links.is_empty(), "{:#?}", g.links);
        let managed = node(&g, "FSWFAKE0000001");
        assert_eq!(managed.kind, NodeKind::Neighbor);
        assert_eq!(managed.mgmt_ip.as_deref(), Some("192.0.2.203"));
        assert_eq!(g.managed.len(), 1, "{:#?}", g.managed);
        assert_eq!(g.managed[0].controller, node(&g, "FW-A").id);
        assert_eq!(g.managed[0].node, managed.id);
        assert_eq!(g.managed[0].kind, "fortilink");
        assert_eq!(g.managed[0].via.as_deref(), over);
        let v = crawl_view::view(&g);
        let fw = v.devices.iter().find(|d| d.hostname == "FW-A").unwrap();
        assert!(fw.neighbors.is_empty(), "{:?}", fw.neighbors);
        assert_eq!(fw.details.managed.len(), 1);
        let m = &fw.details.managed[0];
        assert_eq!(m.device_id, "FSWFAKE0000001");
        assert_eq!(m.discovered_by, Protocol::FortiLink);
        assert_eq!((&m.local_interface, &m.remote_interface), (&None, &None));
        let listed = v
            .not_visited
            .iter()
            .find(|n| n.device_id == "FSWFAKE0000001")
            .expect("listed as not collected");
        assert_eq!(listed.discovered_by, Protocol::FortiLink);
    }
    // The same switch collected on its own address, under a name of its
    // own: known by the serial the firewall lists it by, one node, and
    // the cable LLDP names is the only one.
    let fsw = device(
        "fsw",
        "192.0.2.203",
        "fortiswitch",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "get_system_status",
                    &[("hostname", "FSW-D"), ("serial", "FSWFAKE0000001")],
                )],
            ),
            (
                "neighbor",
                vec![row(
                    "get_switch_lldp_neighbors_detail",
                    &[
                        ("local_if", "port24"),
                        ("proto", "lldp"),
                        ("rem_sysname", "FW-A"),
                        ("rem_port_id", "lan2"),
                    ],
                )],
            ),
        ],
    );
    let g = build_in_every_order(vec![
        firewall(
            None,
            vec![("neighbor", vec![listed(Some("fortilink"), None)])],
        ),
        fsw,
    ]);
    assert_eq!(g.nodes.len(), 2, "{:#?}", g.nodes);
    assert_eq!(g.links.len(), 1, "{:#?}", g.links);
    assert_eq!(port_towards(&g, "FW-A", "FSW-D").as_deref(), Some("lan2"));
    assert_eq!(g.managed.len(), 1);
    assert_eq!(g.managed[0].node, node(&g, "FSW-D").id);
    // An access point is a relation too, whether only its controller
    // knows it or its own LLDP names the switch port its cable is on: the
    // cable is the switch's, and the controller lists both.
    let ap = |name: &str, ip: &str, mac: &str, uplink: Option<&str>| {
        let mut cols = vec![("ap_name", name), ("ap_ip", ip), ("ap_mac", mac)];
        if let Some(sw) = uplink {
            cols.extend([("nbr_switch", sw), ("nbr_port_id", "Gi0/8")]);
        }
        row("get_wireless_controller_wtp_status", &cols)
    };
    let g = build(&[firewall(
        None,
        vec![(
            "ap",
            vec![
                ap("AP-EAST", "192.0.2.51", "02:00:00:00:c5:10", None),
                ap("AP-WEST", "192.0.2.52", "02:00:00:00:c5:20", Some("SW-C")),
            ],
        )],
    )]);
    assert_eq!(g.managed.len(), 2, "{:#?}", g.managed);
    assert!(g.managed.iter().all(|m| m.kind == "controller"));
    assert!(link(&g, "FW-A", "AP-EAST").is_none() && link(&g, "FW-A", "AP-WEST").is_none());
    let v = crawl_view::view(&g);
    let fw = v.devices.iter().find(|d| d.hostname == "FW-A").unwrap();
    assert_eq!(
        fw.details
            .managed
            .iter()
            .map(|n| (n.device_id.as_str(), n.discovered_by))
            .collect::<Vec<_>>(),
        vec![
            ("AP-EAST", Protocol::Controller),
            ("AP-WEST", Protocol::Controller)
        ]
    );
    assert!(link(&g, "SW-C", "AP-WEST").is_some_and(|l| l.kind.is_cable()));
}

/// A CDP neighbour on a port where LLDP names a different bridge is
/// behind that bridge: known, with its address, and no cable from here.
/// Only where the evidence is whole. A bridge that itself speaks CDP on
/// that port passes no other's on, and a neighbour whose capabilities
/// name no bridge passes nothing on: there the port hears two boxes, and
/// something unmanaged joins them.
#[test]
fn a_cdp_neighbour_where_lldp_names_a_bridge_is_behind_the_bridge() {
    let bridge = |caps: &str| {
        row(
            "show_lldp_neighbors_detail",
            &[
                ("local_if", "Gi0/1"),
                ("proto", "lldp"),
                ("rem_sysname", "SW-B"),
                ("rem_chassis_id", "0200.0000.b0a8"),
                ("rem_port_id", "Port 4"),
                ("rem_caps", caps),
            ],
        )
    };
    let by_cdp = |name: &str, ip: &str, port: &str| {
        row(
            "show_cdp_neighbors_detail",
            &[
                ("local_if", "GigabitEthernet0/1"),
                ("proto", "cdp"),
                ("rem_sysname", name),
                ("rem_mgmt_ip", ip),
                ("rem_port_id", port),
            ],
        )
    };
    let ap = || by_cdp("AP-NORTH", "192.0.2.21", "eth1");
    let g = build(&[catalyst(vec![("neighbor", vec![bridge("B"), ap()])])]);
    assert!(link(&g, "SW-C", "AP-NORTH").is_none(), "{:#?}", g.links);
    assert_eq!(
        port_towards(&g, "SW-C", "SW-B").as_deref(),
        Some("GigabitEthernet0/1")
    );
    assert_eq!(g.links.len(), 1);
    let v = crawl_view::view(&g);
    let c = v.devices.iter().find(|d| d.hostname == "SW-C").unwrap();
    assert_eq!(
        c.neighbors
            .iter()
            .map(|n| n.device_id.as_str())
            .collect::<Vec<_>>(),
        vec!["SW-B"]
    );
    let beyond = v
        .not_visited
        .iter()
        .find(|n| n.device_id == "AP-NORTH")
        .expect("known, and not collected");
    assert_eq!(beyond.local_interface, None);
    assert_eq!(beyond.addresses[0].ip, "192.0.2.21");
    // The bridge speaks CDP on that port itself, or what LLDP names is
    // no bridge: nothing is heard through it.
    for rows in [
        vec![bridge("B"), by_cdp("SW-B", "192.0.2.112", "Port 4"), ap()],
        vec![bridge("R"), ap()],
    ] {
        let g = build(&[catalyst(vec![("neighbor", rows)])]);
        assert!(
            g.findings.iter().all(|f| f.kind != "cdp_through_switch"),
            "{:#?}",
            g.findings
        );
        let segment = g
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::UnknownSwitch)
            .expect("a shared segment");
        for name in ["SW-C", "SW-B", "AP-NORTH"] {
            let id = &node(&g, name).id;
            assert!(
                g.links
                    .iter()
                    .any(|l| (&l.a.node == id && l.b.node == segment.id)
                        || (&l.b.node == id && l.a.node == segment.id)),
                "{name} is not on the segment: {:#?}",
                g.links
            );
        }
        assert!(link(&g, "SW-C", "AP-NORTH").is_none());
    }
}

/// A firewall's ARP table lists more than one address under the MAC of
/// the router it sends traffic on to: the router's other addresses, or
/// hosts beyond it. None is a host on the firewall's interface, and the
/// address a switch port's endpoint is given for that MAC is the
/// router's own.
#[test]
fn an_address_under_a_next_hop_s_mac_is_no_host() {
    let arp = |ip: &str, mac: &str, iface: &str| {
        row(
            "get_system_arp",
            &[("ip", ip), ("mac", mac), ("interface", iface)],
        )
    };
    let fw = firewall(
        None,
        vec![
            (
                "arp",
                vec![
                    arp("10.9.9.77", "02:00:00:00:99:02", "lan2"),
                    arp("10.9.9.1", "02:00:00:00:99:02", "lan2"),
                    arp("10.9.9.60", "02:00:00:00:e0:61", "lan2"),
                    arp("192.0.2.60", "02:00:00:00:e0:60", "lan"),
                ],
            ),
            (
                "route",
                vec![row(
                    "get_router_info_routing_table_all",
                    &[
                        ("prefix", "10.20.0.0/16"),
                        ("next_hop", "10.9.9.1"),
                        ("interface", "lan2"),
                        ("proto", "S"),
                    ],
                )],
            ),
        ],
    );
    let g = build(std::slice::from_ref(&fw));
    let mut hosts: Vec<(&str, &str)> = g
        .endpoints
        .iter()
        .map(|e| (e.port.as_str(), e.mac.as_str()))
        .collect();
    hosts.sort();
    assert_eq!(
        hosts,
        vec![("lan", "02000000e060"), ("lan2", "02000000e061")],
        "{:?}",
        g.endpoints
    );
    // A switch learns the router's MAC on an edge port: the box there is
    // the router, at the address the firewall forwards to.
    let sw = switch(
        vec![],
        vec![("mac_table", vec![learned("Port 5", "02:00:00:00:99:02")])],
    );
    let g = build_in_every_order(vec![fw, sw]);
    let router = g
        .endpoints
        .iter()
        .find(|e| e.mac == "020000009902")
        .expect("placed on the switch port");
    assert_eq!(router.port, "Port 5");
    assert_eq!(router.ip.as_deref(), Some("10.9.9.1"));
}

/// A default route's next hop at a public address is the provider's
/// router: a node of its own kind under its address, linked to the device
/// whose route names it on the interface that device's ARP table has it
/// on, never a host and never listed with the neighbours nobody
/// collected. The review screen gets it as a crawl gives it: a neighbour
/// found by the default route, and among what was not visited.
#[test]
fn a_way_out_another_device_hears_is_still_the_firewalls_way_out() {
    let fw = firewall(
        None,
        vec![(
            "route",
            vec![row(
                "get_router_info_routing_table_all",
                &[
                    ("prefix", "0.0.0.0/0"),
                    ("next_hop", "203.0.113.1"),
                    ("interface", "wan1"),
                    ("proto", "S"),
                ],
            )],
        )],
    );
    // A switch between the provider's router and the firewall hears the
    // router over LLDP, with its address.
    let sw = switch(
        vec![row(
            "swctrl_lldp_show",
            &[
                ("local_if", "Port 1"),
                ("proto", "lldp"),
                ("rem_sysname", "PROVIDER-CPE"),
                ("rem_mgmt_ip", "203.0.113.1"),
                ("rem_chassis_id", "02:00:00:00:99:01"),
                ("rem_port_id", "ge-0/0/0"),
            ],
        )],
        vec![],
    );
    let g = build_in_every_order(vec![fw, sw]);
    // The firewall's default route is drawn whoever else hears the router,
    // as a crawl draws it.
    let ways: Vec<&Link> = g
        .links
        .iter()
        .filter(|l| l.kind == LinkKind::DefaultRoute)
        .collect();
    assert_eq!(ways.len(), 1, "{:#?}", g.links);
    assert_eq!(
        port_towards(&g, "FW-A", &g.node(&ways[0].b.node).unwrap().name).as_deref(),
        Some("wan1")
    );
}

#[test]
fn a_default_route_of_a_vrf_is_no_way_out() {
    let fw = firewall(
        None,
        vec![(
            "route",
            vec![row(
                "get_router_info_routing_table_all",
                &[
                    ("prefix", "0.0.0.0/0"),
                    ("next_hop", "198.51.100.1"),
                    ("interface", "wan1"),
                    ("vrf", "INTERNET"),
                    ("proto", "S"),
                ],
            )],
        )],
    );
    let g = build_in_every_order(vec![fw]);
    assert!(
        g.nodes.iter().all(|n| n.kind != NodeKind::WayOut),
        "{:#?}",
        g.nodes
    );
}

/// A virtual domain is a firewall of its own: its table is named, and its
/// default route is a way out as a global table's is. Each one's is drawn.
#[test]
fn each_virtual_domains_default_route_is_a_way_out() {
    let default = |vdom: &str, hop: &str, port: &str| {
        let mut r = row(
            "get_router_info_routing_table_all",
            &[
                ("prefix", "0.0.0.0/0"),
                ("next_hop", hop),
                ("interface", port),
                ("vrf", vdom),
                ("proto", "S"),
            ],
        );
        r.extra
            .insert("_context".into(), format!("vdom:{vdom}").into());
        r
    };
    let fw = firewall(
        None,
        vec![(
            "route",
            vec![
                default("root", "198.51.100.1", "wan1"),
                default("BRANCH", "192.0.2.65", "wan2"),
            ],
        )],
    );
    let g = build_in_every_order(vec![fw]);
    let mut ways: Vec<(Option<String>, String)> = g
        .links
        .iter()
        .filter(|l| l.kind == LinkKind::DefaultRoute)
        .map(|l| (l.a.port.clone(), g.node(&l.b.node).unwrap().name.clone()))
        .collect();
    ways.sort();
    assert_eq!(
        ways,
        vec![
            (Some("wan1".into()), "198.51.100.1".into()),
            (Some("wan2".into()), "192.0.2.65".into()),
        ]
    );
    // The crawl's own shape says them as well.
    let hops = &crawl_view::view(&g).devices[0].details.default_next_hops;
    assert_eq!(hops.len(), 2, "{hops:?}");
}

#[test]
fn a_public_default_next_hop_is_the_way_out() {
    use corelens_discover::types::{DeviceClass, Protocol};
    let arp = |ip: &str, mac: &str, iface: &str| {
        row(
            "get_system_arp",
            &[("ip", ip), ("mac", mac), ("interface", iface)],
        )
    };
    let default = |hops: &str, iface: &str| {
        row(
            "get_router_info_routing_table_all",
            &[
                ("prefix", "0.0.0.0/0"),
                ("next_hop", hops),
                ("interface", iface),
                ("proto", "S"),
            ],
        )
    };
    let fw = firewall(
        None,
        vec![
            (
                "arp",
                vec![
                    arp("203.0.113.1", "02:00:00:00:99:01", "wan1"),
                    arp("192.0.2.60", "02:00:00:00:e0:60", "lan"),
                ],
            ),
            (
                "route",
                vec![
                    default("203.0.113.1", "wan2"),
                    default("198.51.100.1", "wan2"),
                    // One a collected device owns is that device.
                    default("192.0.2.112", "lan"),
                    // A private next hop is the network's own router.
                    default("10.9.9.1", "lan2"),
                ],
            ),
        ],
    );
    // The switch learns the provider's MAC on a port of its own.
    let sw = switch(
        vec![],
        vec![("mac_table", vec![learned("Port 7", "02:00:00:00:99:01")])],
    );
    let g = build_in_every_order(vec![fw, sw]);
    let ways: Vec<&Node> = g
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::WayOut)
        .collect();
    assert_eq!(
        ways.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(),
        vec!["198.51.100.1", "203.0.113.1"],
        "{:#?}",
        g.nodes
    );
    assert_eq!(g.nodes.len(), 4, "{:#?}", g.nodes);
    let out = node(&g, "203.0.113.1");
    assert_eq!(out.role.as_deref(), Some("router"));
    assert_eq!(out.mgmt_ip.as_deref(), Some("203.0.113.1"));
    assert!(out.macs.contains("020000009901"));
    // On the interface ARP has it on, not the one the route was read with.
    let l = link(&g, "FW-A", "203.0.113.1").expect("linked");
    assert_eq!(l.kind, LinkKind::DefaultRoute);
    assert_eq!(
        port_towards(&g, "FW-A", "203.0.113.1").as_deref(),
        Some("wan1")
    );
    // No ARP entry: the interface of the route that has this next hop alone.
    assert_eq!(
        port_towards(&g, "FW-A", "198.51.100.1").as_deref(),
        Some("wan2")
    );
    assert_eq!(g.links.len(), 2, "{:#?}", g.links);
    // Never a host, on the firewall or on the switch that learned its MAC.
    assert_eq!(
        g.endpoints
            .iter()
            .map(|e| e.mac.as_str())
            .collect::<Vec<_>>(),
        vec!["02000000e060"],
        "{:?}",
        g.endpoints
    );
    assert!(g.unplaced.is_empty(), "{:?}", g.unplaced);
    assert!(
        g.findings
            .iter()
            .all(|f| f.kind != "neighbors_not_collected"),
        "{:#?}",
        g.findings
    );
    let v = crawl_view::view(&g);
    let fw = v.devices.iter().find(|d| d.hostname == "FW-A").unwrap();
    let out = fw
        .neighbors
        .iter()
        .find(|n| n.device_id == "203.0.113.1")
        .expect("a neighbour of the firewall");
    assert_eq!(out.discovered_by, Protocol::DefaultRoute);
    assert_eq!(out.class, DeviceClass::Router);
    assert_eq!(out.local_interface.as_deref(), Some("wan1"));
    assert_eq!(out.remote_interface, None);
    assert_eq!(out.addresses[0].ip, "203.0.113.1");
    assert_eq!(out.chassis_id.as_deref(), Some("020000009901"));
    assert!(fw.attached.iter().all(|a| a.mac != "020000009901"));
    // Every next hop of the default route, the device's one default next
    // hop first, each on the interface its own route names.
    assert_eq!(fw.default_next_hop.as_deref(), Some("203.0.113.1"));
    assert_eq!(
        serde_json::to_value(fw).unwrap()["defaultNextHops"],
        serde_json::json!([
            { "address": "203.0.113.1", "interface": "wan2" },
            { "address": "198.51.100.1", "interface": "wan2" },
            { "address": "192.0.2.112", "interface": "lan" },
            { "address": "10.9.9.1", "interface": "lan2" },
        ])
    );
    assert_eq!(v.devices.len(), 2, "the way out is no device of the run");
    let mut listed: Vec<(&str, Protocol)> = v
        .not_visited
        .iter()
        .map(|n| (n.device_id.as_str(), n.discovered_by))
        .collect();
    listed.sort_by_key(|(n, _)| n.to_string());
    assert_eq!(
        listed,
        vec![
            ("198.51.100.1", Protocol::DefaultRoute),
            ("203.0.113.1", Protocol::DefaultRoute)
        ]
    );
}

/// A way out that appears between two runs is worded as the way out: the
/// device, the interface it leaves by and the next hop, known by the
/// default route. It is no cable and is not worded as one with a
/// confidence.
#[test]
fn a_way_out_that_appears_or_goes_is_worded_as_the_way_out() {
    let with_route = || {
        firewall(
            None,
            vec![(
                "route",
                vec![row(
                    "get_router_info_routing_table_all",
                    &[
                        ("prefix", "0.0.0.0/0"),
                        ("next_hop", "203.0.113.1"),
                        ("interface", "wan1"),
                        ("proto", "S"),
                    ],
                )],
            )],
        )
    };
    let (before_devices, after_devices) = (vec![firewall(None, vec![])], vec![with_route()]);
    let (before, after) = (build(&before_devices), build(&after_devices));
    let side = |graph, devices| diff::Side { graph, devices };
    let appeared = diff::diff(side(&before, &before_devices), side(&after, &after_devices));
    let links: Vec<_> = appeared
        .changes
        .iter()
        .filter(|c| c.kind == "link")
        .map(|c| {
            (
                c.change.as_str(),
                c.subject.as_str(),
                c.before.as_str(),
                c.after.as_str(),
            )
        })
        .collect();
    assert_eq!(
        links,
        vec![(
            "new",
            "FW-A wan1: the way out by 203.0.113.1",
            "",
            "the next hop of its default route"
        )]
    );
    let gone = diff::diff(side(&after, &after_devices), side(&before, &before_devices));
    let links: Vec<_> = gone
        .changes
        .iter()
        .filter(|c| c.kind == "link")
        .map(|c| {
            (
                c.change.as_str(),
                c.subject.as_str(),
                c.before.as_str(),
                c.after.as_str(),
            )
        })
        .collect();
    assert_eq!(
        links,
        vec![(
            "lost",
            "FW-A wan1: the way out by 203.0.113.1",
            "the next hop of its default route",
            ""
        )]
    );
}

/// What a firewall's own lists know and no table has: a host is on the
/// interface the list has it on, marked as known by the list; a wireless
/// client is on its network, with the access point it is on by the name
/// that access point's node carries, whether the list names the access
/// point or a lease gives its serial. A row that names no place places
/// nothing; a MAC a forwarding table placed stays where that put it; a MAC
/// the ARP table has is left to the ARP table's own rules; and a device
/// the graph knows by the name the list gives it is no host.
#[test]
fn hosts_only_a_firewalls_own_lists_know_are_on_the_interface_the_list_names() {
    let listed = |mac: &str, cols: &[(&str, &str)], extra: serde_json::Value| {
        let mut columns = vec![("mac", mac)];
        columns.extend_from_slice(cols);
        let mut r = row("diagnose_user_device_list", &columns);
        r.extra = extra.as_object().cloned().unwrap_or_default();
        r
    };
    let none = || serde_json::json!({});
    let mut access_point = row(
        "get_wireless_controller_wtp_status",
        &[
            ("ap_name", "AP-NORTH"),
            ("ap_ip", "192.0.2.21"),
            ("ap_mac", "02:00:00:00:c0:a2"),
        ],
    );
    access_point
        .extra
        .insert("serial".into(), serde_json::json!("FAKEAP000001"));
    let fw = firewall(
        None,
        vec![
            ("ap", vec![access_point]),
            (
                "arp",
                vec![row(
                    "get_system_arp",
                    &[
                        ("ip", "192.0.2.254"),
                        ("mac", "02:00:00:00:e0:fe"),
                        ("interface", "lan"),
                    ],
                )],
            ),
            (
                "route",
                vec![row(
                    "get_router_info_routing_table_all",
                    &[
                        ("prefix", "10.20.0.0/16"),
                        ("next_hop", "192.0.2.254"),
                        ("interface", "lan"),
                        ("proto", "S"),
                    ],
                )],
            ),
            (
                "endpoint",
                vec![
                    // In a list alone, on an interface.
                    listed(
                        "02:00:00:00:e1:01",
                        &[
                            ("port", "lan"),
                            ("ip", "192.0.2.61"),
                            ("seen_via", "device list"),
                        ],
                        none(),
                    ),
                    // A wireless client the list names the access point of.
                    listed(
                        "02:00:00:00:e1:02",
                        &[
                            ("port", "guest"),
                            ("ip", "192.0.2.62"),
                            ("seen_via", "device list"),
                            ("switch", "AP-NORTH"),
                        ],
                        serde_json::json!({ "ssid": "GUEST-NET" }),
                    ),
                    // A wireless lease that gives the access point's serial.
                    listed(
                        "02:00:00:00:e1:03",
                        &[
                            ("port", "guest"),
                            ("ip", "192.0.2.63"),
                            ("seen_via", "dhcp"),
                        ],
                        serde_json::json!({ "ssid": "GUEST-NET", "ap_serial": "FAKEAP000001" }),
                    ),
                    // A wireless lease that names no interface: on its network.
                    listed(
                        "02:00:00:00:e1:04",
                        &[("seen_via", "dhcp")],
                        serde_json::json!({ "ssid": "GUEST-NET" }),
                    ),
                    // Names no place.
                    listed("02:00:00:00:e1:05", &[("seen_via", "device list")], none()),
                    // The switch's forwarding table has it on a port.
                    listed(
                        "02:00:00:00:e1:06",
                        &[("port", "lan"), ("seen_via", "device list")],
                        none(),
                    ),
                    // The ARP table has it: the router a route sends to.
                    listed(
                        "02:00:00:00:e0:fe",
                        &[
                            ("port", "lan"),
                            ("ip", "192.0.2.254"),
                            ("seen_via", "device list"),
                        ],
                        none(),
                    ),
                    // The switch itself, by the name the list gives it.
                    listed(
                        "02:00:00:00:b0:a9",
                        &[("port", "lan"), ("seen_via", "device list")],
                        none(),
                    ),
                ],
            ),
            (
                "endpoint_profile",
                vec![row(
                    "diagnose_user_device_list",
                    &[
                        ("mac", "02:00:00:00:b0:a9"),
                        ("host_name", "SW-B.example.net"),
                    ],
                )],
            ),
        ],
    );
    let sw = switch(
        vec![],
        vec![("mac_table", vec![learned("Port 3", "02:00:00:00:e1:06")])],
    );
    let g = build_in_every_order(vec![fw, sw]);
    let v = crawl_view::view(&g);
    let fw =
        serde_json::to_value(v.devices.iter().find(|d| d.hostname == "FW-A").unwrap()).unwrap();
    let mut on_firewall: Vec<_> = fw["attached"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            (
                a["mac"].as_str().unwrap().to_string(),
                a["port"].as_str().unwrap().to_string(),
                a["portKind"].as_str().unwrap().to_string(),
                a["address"].as_str().map(str::to_string),
                a.get("accessPoint")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            )
        })
        .collect();
    on_firewall.sort();
    let host = |mac: &str, port: &str, kind: &str, ip: Option<&str>, ap: Option<&str>| {
        (
            mac.to_string(),
            port.to_string(),
            kind.to_string(),
            ip.map(str::to_string),
            ap.map(str::to_string),
        )
    };
    assert_eq!(
        on_firewall,
        vec![
            host(
                "02000000e101",
                "lan",
                "l3_interface",
                Some("192.0.2.61"),
                None
            ),
            host(
                "02000000e102",
                "guest",
                "ssid",
                Some("192.0.2.62"),
                Some("AP-NORTH")
            ),
            host(
                "02000000e103",
                "guest",
                "ssid",
                Some("192.0.2.63"),
                Some("AP-NORTH")
            ),
            host("02000000e104", "GUEST-NET", "ssid", None, None),
        ]
    );
    // Each says how it was placed.
    let source = |mac: &str| {
        g.endpoints
            .iter()
            .find(|e| e.mac == mac)
            .map(|e| (e.source, node_name(&g, &e.switch), e.port.clone()))
    };
    assert_eq!(
        source("02000000e101"),
        Some((Sighting::DeviceList, "FW-A".to_string(), "lan".to_string()))
    );
    assert_eq!(
        source("02000000e106"),
        Some((Sighting::MacTable, "SW-B".to_string(), "Port 3".to_string()))
    );
    assert_eq!(
        serde_json::to_value(Sighting::DeviceList).unwrap(),
        "device_list"
    );
    for nowhere in ["02000000e105", "02000000e0fe", "02000000b0a9"] {
        assert_eq!(source(nowhere), None, "{nowhere}");
    }
}

/// A collected firewall whose interface MAC a switch learned on a port is
/// placed on that port, its own interface named: the switch lists the
/// firewall there, and the firewall does not list the switch as a host on
/// its own interface.
#[test]
fn a_box_placed_by_its_interface_mac_does_not_list_its_finder_as_a_host() {
    let fw = firewall(
        None,
        vec![(
            "interface",
            vec![row(
                "get_system_interface",
                &[("name", "lan2"), ("mac", "02:00:00:00:a0:49")],
            )],
        )],
    );
    let sw = switch(
        vec![],
        vec![("mac_table", vec![learned("Port 5", "02:00:00:00:a0:49")])],
    );
    let g = build_in_every_order(vec![fw, sw]);
    let l = link(&g, "SW-B", "FW-A").expect("placed by its MAC");
    assert_eq!(l.kind, LinkKind::InferredMac);
    assert_eq!(
        (
            port_towards(&g, "SW-B", "FW-A").as_deref(),
            port_towards(&g, "FW-A", "SW-B").as_deref()
        ),
        (Some("Port 5"), Some("lan2"))
    );
    let v = crawl_view::view(&g);
    let of = |name: &str| v.devices.iter().find(|d| d.hostname == name).unwrap();
    let on_switch: Vec<_> = of("SW-B")
        .attached
        .iter()
        .map(|a| (a.hostname.as_deref(), a.port.as_str()))
        .collect();
    assert_eq!(on_switch, vec![(Some("FW-A"), "Port 5")]);
    assert!(of("FW-A").attached.is_empty(), "{:?}", of("FW-A").attached);
}

/// A forwarding table that writes a port short (`XGE1/0/1`) means the
/// port the interface table writes in full: what is learned there on the
/// way to the next switch is in transit, not a host on the uplink, and a
/// host on an edge port is on that port by the device's own name for it.
#[test]
fn a_forwarding_table_s_short_port_name_is_the_cabled_port_for_hosts_too() {
    let learned_on = |port: &str, mac: &str| {
        row(
            "display_mac_address",
            &[
                ("interface", port),
                ("mac", mac),
                ("type", "Learned"),
                ("vlan", "99"),
            ],
        )
    };
    let g = build_in_every_order(vec![
        comware_switch(
            "core",
            "CW-CORE",
            "192.0.2.31",
            ("Ten-GigabitEthernet1/0/1", "XGE1/0/1"),
            (
                "CW-ACC",
                "0200-0000-ac02",
                "192.0.2.32",
                "Ten-GigabitEthernet1/0/49",
            ),
            vec![learned_on("XGE1/0/1", "0200-0000-e001")],
        ),
        comware_switch(
            "acc",
            "CW-ACC",
            "192.0.2.32",
            ("Ten-GigabitEthernet1/0/49", "XGE1/0/49"),
            (
                "CW-CORE",
                "0200-0000-c001",
                "192.0.2.31",
                "Ten-GigabitEthernet1/0/1",
            ),
            vec![learned_on("GE1/0/1", "0200-0000-e002")],
        ),
    ]);
    assert_eq!(g.links.len(), 1, "{:#?}", g.links);
    assert_eq!(
        g.endpoints
            .iter()
            .map(|e| (node_name(&g, &e.switch), e.port.as_str(), e.mac.as_str()))
            .collect::<Vec<_>>(),
        vec![("CW-ACC".to_string(), "GigabitEthernet1/0/1", "02000000e002")],
        "{:?}",
        g.endpoints
    );
    assert_eq!(g.unplaced.len(), 1, "{:?}", g.unplaced);
    assert_eq!(g.unplaced[0].mac, "02000000e001");
    assert_eq!(
        g.unplaced[0].seen_on,
        vec![(
            node(&g, "CW-CORE").id.clone(),
            "Ten-GigabitEthernet1/0/1".to_string()
        )]
    );
}

fn node_name(g: &Graph, id: &str) -> String {
    g.node(id).map(|n| n.name.clone()).unwrap_or_default()
}

/// A neighbour described only by a software banner that was cut before
/// its version shows the model the banner names, not the banner. A
/// description that names no model is left as it is.
#[test]
fn a_banner_cut_before_its_version_still_gives_its_model() {
    let described = |text: &str| {
        let g = build(&[catalyst(vec![(
            "neighbor",
            vec![row(
                "show_lldp_neighbors_detail",
                &[
                    ("local_if", "Gi0/2"),
                    ("proto", "lldp"),
                    ("rem_sysname", "SW-E"),
                    ("rem_chassis_id", "0200.0000.e080"),
                    ("rem_platform", text),
                    ("rem_port_id", "Gi0/1"),
                ],
            )],
        )])]);
        let n = node(&g, "SW-E").clone();
        assert_eq!(n.platform.as_deref(), Some(text));
        (n.model.unwrap_or_default(), n.version)
    };
    assert_eq!(
        described("Cisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M)"),
        ("C2960CX".to_string(), None)
    );
    // Cut inside the image name.
    assert_eq!(
        described("Cisco IOS Software, C2960CX Software (C2960CX-UNIV"),
        ("C2960CX".to_string(), None)
    );
    assert_eq!(
        described(
            "Cisco IOS Software, C3560CX Software (C3560CX-UNIVERSALK9-M), Version 15.2(7)E4, RELEASE SOFTWARE (fc2)"
        ),
        ("C3560CX".to_string(), Some("15.2(7)E4".to_string()))
    );
    // The software's own name is no model.
    let named_none = "Cisco IOS Software [Cupertino], Catalyst L3 Switch Software (CAT9K_IOSXE)";
    assert_eq!(described(named_none), (named_none.to_string(), None));
    let nexus = "Cisco Nexus Operating System (NX-OS) Software";
    assert_eq!(described(nexus), (nexus.to_string(), None));
}

/// What kind of place a sighting names follows from the table that placed
/// it, whatever the device listing it is. A router with switch ports has
/// a host in its forwarding table on a socket and another only in its ARP
/// table on a routed port; a firewall knows a host by an interface, and
/// one its lease list has on a wireless network by that network; a host a
/// switch learned only towards the firewall is on the firewall's
/// interface; a controller's wireless client is on its access point's
/// wireless network. The count of others on the port is a count only on
/// a switch port.
#[test]
fn a_sighting_names_the_kind_of_place_by_the_table_that_placed_it() {
    use corelens_discover::crawl::PortKind;
    let arp = |command: &str, ip: &str, mac: &str, iface: &str| {
        row(command, &[("ip", ip), ("mac", mac), ("interface", iface)])
    };
    let router = device(
        "r1",
        "192.0.2.65",
        "cisco_ios",
        "router",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[("hostname", "R-1"), ("serial", "FAKER000001")],
                )],
            ),
            (
                "interface",
                ["GigabitEthernet0/0", "GigabitEthernet0/1/0", "Vlan10"]
                    .iter()
                    .map(|n| row("show_interfaces", &[("name", n)]))
                    .collect(),
            ),
            (
                "mac_table",
                vec![row(
                    "show_mac_address_table",
                    &[
                        ("vlan", "10"),
                        ("mac", "0200.0000.e101"),
                        ("interface", "Gi0/1/0"),
                        ("type", "DYNAMIC"),
                    ],
                )],
            ),
            (
                "arp",
                vec![
                    arp("show_ip_arp", "192.0.2.70", "0200.0000.e101", "Vlan10"),
                    arp(
                        "show_ip_arp",
                        "198.51.100.9",
                        "0200.0000.e102",
                        "GigabitEthernet0/0",
                    ),
                ],
            ),
        ],
    );
    // The lease list of a firewall that runs access points names the
    // wireless network a client joined.
    let mut lease = row(
        "execute_dhcp_lease_list",
        &[
            ("mac", "02:00:00:00:e2:02"),
            ("ip", "192.0.2.132"),
            ("port", "guests"),
            ("seen_via", "dhcp"),
        ],
    );
    lease.extra.insert("ssid".into(), "LAB-GUESTS".into());
    let mut roaming = row(
        "execute_dhcp_lease_list",
        &[
            ("mac", "02:00:00:00:e2:04"),
            ("ip", "192.0.2.134"),
            ("port", "staff"),
            ("seen_via", "dhcp"),
        ],
    );
    roaming.extra.insert("ssid".into(), "Te 5 LAB".into());
    let fw = firewall(
        Some("02:00:00:00:a0:48"),
        vec![
            (
                "arp",
                vec![
                    arp("get_system_arp", "192.0.2.50", "02:00:00:00:e0:50", "lan"),
                    arp("get_system_arp", "192.0.2.131", "02:00:00:00:e2:01", "lan"),
                    arp("get_system_arp", "192.0.2.133", "02:00:00:00:e2:03", "lan"),
                    arp(
                        "get_system_arp",
                        "192.0.2.132",
                        "02:00:00:00:e2:02",
                        "guests",
                    ),
                ],
            ),
            ("endpoint", vec![lease, roaming]),
        ],
    );
    // The switch hears an access point on its second port and learns two
    // hosts towards it: one the firewall's lease list has on a wireless
    // network, one nothing else knows.
    let mut heard = heard_fw();
    heard.extend([heard_ap_by_address(), heard_ap_by_name()]);
    let sw = switch(
        heard,
        vec![(
            "mac_table",
            vec![
                learned("Port 8", "02:00:00:00:e0:50"),
                learned("Port 3", "02:00:00:00:e3:01"),
                learned("Port 2", "02:00:00:00:e2:04"),
                learned("Port 2", "02:00:00:00:e2:05"),
            ],
        )],
    );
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
                        ("ap_ip", "192.0.2.24"),
                        ("ap_mac", "0200.0000.0a01"),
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
    let g = build_in_every_order(vec![router, fw, sw, wlc]);
    let v = crawl_view::view(&g);
    let seen = |host: &str, mac: &str| {
        let d = v
            .devices
            .iter()
            .find(|d| d.hostname == host)
            .unwrap_or_else(|| panic!("no {host}"));
        let a = d
            .attached
            .iter()
            .find(|a| a.mac == mac)
            .unwrap_or_else(|| panic!("{mac} not listed by {host}: {:#?}", d.attached));
        (a.port.clone(), a.port_kind, a.port_population)
    };
    assert_eq!(
        seen("R-1", "02000000e101"),
        ("Gi0/1/0".to_string(), PortKind::SwitchPort, 1),
        "a router's forwarding table names a socket"
    );
    assert_eq!(
        seen("R-1", "02000000e102"),
        ("Gi0/0".to_string(), PortKind::L3Interface, 0),
        "its ARP table names a routed interface"
    );
    assert_eq!(
        seen("SW-B", "02000000e301"),
        ("Port 3".to_string(), PortKind::SwitchPort, 1)
    );
    assert_eq!(
        seen("FW-A", "02000000e050"),
        ("lan".to_string(), PortKind::L3Interface, 0),
        "learned only towards the firewall, placed by its ARP table"
    );
    assert_eq!(
        seen("FW-A", "02000000e201"),
        ("lan".to_string(), PortKind::L3Interface, 0)
    );
    assert_eq!(
        seen("FW-A", "02000000e202"),
        ("guests".to_string(), PortKind::Ssid, 0),
        "the lease list has it on a wireless network"
    );
    assert_eq!(
        seen("AP-1", "027000000001"),
        ("WLAN 1".to_string(), PortKind::Ssid, 0),
        "a controller's wireless client"
    );
    assert_eq!(
        seen("AP-NORTH", "02000000e204"),
        ("Te 5 LAB".to_string(), PortKind::Ssid, 0),
        "learned towards an access point, and the lease list names its network as written"
    );
    assert_eq!(
        seen("AP-NORTH", "02000000e205"),
        (String::new(), PortKind::SwitchPort, 1),
        "learned towards an access point and nothing says by wire or by radio"
    );
    // Three hosts in the network behind an interface are no crowd behind
    // a switch port: they stay listed where unknown switches are left out.
    let plain = crawl_view::view_with(
        &g,
        &crawl_view::ViewOptions {
            placeholders: false,
            ..Default::default()
        },
    );
    let fw = plain.devices.iter().find(|d| d.hostname == "FW-A").unwrap();
    assert_eq!(
        fw.attached.iter().filter(|a| a.port == "lan").count(),
        3,
        "{:#?}",
        fw.attached
    );
    // The table decides, not the device: what an ARP table has on a
    // switch's VLAN interface is in that network, on no socket.
    let mut g = g;
    g.endpoints.push(Endpoint {
        switch: node(&g, "SW-B").id.clone(),
        port: "Vlan20".into(),
        mac: "02000000e401".into(),
        source: Sighting::Arp,
        ..Default::default()
    });
    let v = crawl_view::view(&g);
    let sw = v.devices.iter().find(|d| d.hostname == "SW-B").unwrap();
    let on_vlan = sw
        .attached
        .iter()
        .find(|a| a.mac == "02000000e401")
        .unwrap();
    assert_eq!(
        (on_vlan.port_kind, on_vlan.port_population),
        (PortKind::L3Interface, 0)
    );
    // And the graph says so in the word the page reads.
    assert_eq!(
        serde_json::to_value(&g.endpoints).unwrap()[g.endpoints.len() - 1]["source"],
        "arp"
    );
}

/// A neighbour that advertised no address says which kind of table gave
/// it one: an ARP table, or a forwarding table that lists the address
/// each MAC used.
#[test]
fn the_view_says_which_kind_of_table_gave_a_neighbour_its_address() {
    let silent = |port: &str, chassis: &str, name: &str| {
        row(
            "swctrl_lldp_show",
            &[
                ("local_if", port),
                ("proto", "lldp"),
                ("rem_chassis_id", chassis),
                ("rem_port_id", "port8"),
                ("rem_sysname", name),
            ],
        )
    };
    // One reply that is both the switch's forwarding table and the
    // addresses it saw.
    let listed = row(
        "swctrl_mac_show",
        &[
            ("interface", "Port 5"),
            ("ip", "192.0.2.203"),
            ("mac", "02:00:00:00:d0:4b"),
        ],
    );
    let fw = firewall(
        Some("02:00:00:00:a0:48"),
        vec![(
            "arp",
            vec![row(
                "get_system_arp",
                &[
                    ("ip", "192.0.2.204"),
                    ("mac", "02:00:00:00:d0:4c"),
                    ("interface", "lan"),
                ],
            )],
        )],
    );
    let g = build_in_every_order(vec![
        fw,
        switch(
            vec![
                silent("Port 5", "02:00:00:00:d0:4b", "FSW-D"),
                silent("Port 6", "02:00:00:00:d0:4c", "FSW-E"),
            ],
            vec![("mac_table", vec![listed.clone()]), ("arp", vec![listed])],
        ),
    ]);
    assert_eq!(
        g.arp_addresses[&node(&g, "FSW-D").id].source,
        AddressSource::MacTable
    );
    assert_eq!(
        g.arp_addresses[&node(&g, "FSW-E").id].source,
        AddressSource::Arp
    );
    let v = crawl_view::view(&g);
    let said = |name: &str| {
        let seen: Vec<_> = v
            .not_visited
            .iter()
            .chain(v.devices.iter().flat_map(|d| d.neighbors.iter()))
            .filter(|n| n.short_name == name)
            .map(|n| (n.addresses[0].ip.clone(), n.address_source.clone()))
            .collect();
        assert!(!seen.is_empty(), "{name} is not in the view");
        assert!(seen.windows(2).all(|w| w[0] == w[1]), "{seen:?}");
        seen[0].clone()
    };
    assert_eq!(
        said("FSW-D"),
        ("192.0.2.203".to_string(), Some("mac_table".to_string()))
    );
    assert_eq!(
        said("FSW-E"),
        ("192.0.2.204".to_string(), Some("arp".to_string()))
    );
}

/// The way out a default route names is no cable, so it holds no port: a
/// link entered by hand on the interface the route leaves by, and one
/// read from another such interface's description, are drawn beside it,
/// and it stays what it was.
#[test]
fn a_way_out_holds_no_port_against_a_link_entered_or_described() {
    use corelens_discover::types::Protocol;
    let default = |hop: &str, iface: &str| {
        row(
            "get_router_info_routing_table_all",
            &[
                ("prefix", "0.0.0.0/0"),
                ("next_hop", hop),
                ("interface", iface),
                ("proto", "S"),
            ],
        )
    };
    let fw = firewall(
        None,
        vec![
            (
                "route",
                vec![
                    default("203.0.113.1", "wan1"),
                    default("198.51.100.1", "wan2"),
                ],
            ),
            (
                "interface",
                vec![row(
                    "get_system_interface",
                    &[("name", "wan2"), ("descr", "TO SW-B Port 6")],
                )],
            ),
        ],
    );
    let options = BuildOptions {
        description_pattern: Some(r"^TO (?P<device>\S+) (?P<port>.+)$".into()),
        manual_links: vec![ManualLink {
            a: "FW-A".into(),
            a_port: "wan1".into(),
            b: "SW-B".into(),
            b_port: "Port 7".into(),
        }],
    };
    let g = build_with(&[fw, switch(vec![], vec![])], &options);
    let mut drawn: Vec<(LinkKind, Option<&str>, &str)> = g
        .links
        .iter()
        .map(|l| {
            (
                l.kind,
                l.a.port.as_deref(),
                g.node(&l.b.node).map(|n| n.name.as_str()).unwrap_or(""),
            )
        })
        .collect();
    drawn.sort();
    assert_eq!(
        drawn,
        vec![
            (LinkKind::Description, Some("wan2"), "SW-B"),
            (LinkKind::Manual, Some("wan1"), "SW-B"),
            (LinkKind::DefaultRoute, Some("wan1"), "203.0.113.1"),
            (LinkKind::DefaultRoute, Some("wan2"), "198.51.100.1"),
        ],
        "{:#?}",
        g.links
    );
    let v = crawl_view::view(&g);
    assert!(
        v.not_visited
            .iter()
            .all(|n| n.discovered_by == Protocol::DefaultRoute),
        "{:#?}",
        v.not_visited
    );
    assert_eq!(v.not_visited.len(), 2);
}
