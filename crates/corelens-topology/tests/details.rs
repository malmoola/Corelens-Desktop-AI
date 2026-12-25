//! A collected device's own tables as the page reads them: spanning tree
//! with the ports it holds back, in each shape the catalogs' parsers give
//! a tree (three IOS commands about one tree, Comware's and VRP's whole
//! words, NX-OS's ports inside the tree's own row, Junos's short forms,
//! EOS's and FortiSwitch's instances), port states, VLAN modes, VLANs and
//! uptime. Rows as a collection stores them; invented names, documentation
//! addresses and locally administered MACs only.

use std::collections::BTreeMap;

use corelens_discover::crawl::CrawledDevice;
use corelens_discover::types::DeviceClass;
use corelens_topology::*;
use serde_json::{json, Value};

fn row(command: &str, cols: &[(&str, &str)], extra: Value) -> Row {
    Row {
        command: command.into(),
        columns: cols
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        extra: extra.as_object().cloned().unwrap_or_default(),
        at: None,
    }
}

fn device(id: &str, os: &str, role: Option<&str>, tables: Vec<(&str, Vec<Row>)>) -> DeviceIn {
    let mut t: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    t.insert(
        "device".into(),
        vec![row(
            "show_version",
            &[
                ("hostname", &id.to_uppercase()),
                ("serial", &format!("FAKE{}", id.to_uppercase())),
            ],
            json!({}),
        )],
    );
    for (name, rows) in tables {
        t.entry(name.to_string()).or_default().extend(rows);
    }
    let n = id.bytes().map(u32::from).sum::<u32>() % 200 + 1;
    DeviceIn {
        device_id: id.into(),
        host: format!("192.0.2.{n}"),
        os: Some(os.into()),
        role: role.map(str::to_string),
        prompt: format!("{}#", id.to_uppercase()),
        version_text: String::new(),
        tables: t,
    }
}

fn seen(devices: &[DeviceIn], id: &str) -> CrawledDevice {
    let view = crawl_view::view(&build(devices));
    view.devices
        .iter()
        .find(|d| d.hostname == id.to_uppercase())
        .unwrap_or_else(|| panic!("no {id} among {:?}", view.devices))
        .clone()
}

fn one(id: &str, os: &str, tables: Vec<(&str, Vec<Row>)>) -> CrawledDevice {
    seen(&[device(id, os, Some("switch"), tables)], id)
}

/// Each tree as its name, whether this switch is its root, its root port
/// and its ports as `port role state`.
fn trees(d: &CrawledDevice) -> Vec<(String, bool, Option<String>, Vec<String>)> {
    d.details
        .spanning_tree
        .iter()
        .map(|i| {
            (
                i.instance.clone(),
                i.is_root,
                i.root_port.clone(),
                i.ports
                    .iter()
                    .map(|p| format!("{} {} {}", p.port, p.role, p.state))
                    .collect(),
            )
        })
        .collect()
}

fn held_back(d: &CrawledDevice) -> Vec<String> {
    let mut out: Vec<String> = d
        .details
        .spanning_tree
        .iter()
        .flat_map(|i| i.ports.iter().filter(|p| p.is_blocked()))
        .map(|p| p.port.clone())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// IOS answers about one tree in three commands: the port table by VLAN
/// number in IOS's short words, the root summary by `VLAN0010`, and the
/// detail by `VLAN0010` in whole words and long port names. They are one
/// tree with each port once.
#[test]
fn three_ios_commands_about_one_tree_are_one_tree() {
    let brief = |port: &str, role: &str, state: &str, cost: &str| {
        row(
            "show_spanning_tree",
            &[
                ("instance", "10"),
                ("interface", port),
                ("role", role),
                ("state", state),
                ("cost", cost),
            ],
            json!({"port_id": "1", "port_priority": "128", "type": "P2p"}),
        )
    };
    let detail = |port: &str, role: &str, state: &str| {
        row(
            "show_spanning_tree_detail",
            &[
                ("instance", "VLAN0010"),
                ("interface", port),
                ("role", role),
                ("state", state),
                ("bridge_prio", "32778"),
                ("root_bridge", "0200.5e00.0001"),
            ],
            json!({"bridge_mac": "0200.5e00.0021", "port_id": "128.1"}),
        )
    };
    let d = one(
        "acc-a",
        "cisco_ios",
        vec![(
            "stp",
            vec![
                brief("Gi1/0/1", "Desg", "FWD", "4"),
                brief("Te1/1/3", "Altn", "BLK", "2"),
                brief("Po1", "Root", "FWD", "1"),
                row(
                    "show_spanning_tree_root",
                    &[
                        ("instance", "VLAN0010"),
                        ("root_bridge", "0200.5e00.0001"),
                        ("root_port", "Po1"),
                        ("bridge_prio", "24586"),
                    ],
                    json!({"root_cost": "2"}),
                ),
                detail("GigabitEthernet1/0/1", "designated", "forwarding"),
                detail("TenGigabitEthernet1/1/3", "alternate", "blocking"),
                detail("Port-channel1", "root", "forwarding"),
            ],
        )],
    );
    assert_eq!(
        trees(&d),
        vec![(
            "VLAN0010".to_string(),
            false,
            Some("Port-channel1".to_string()),
            vec![
                "Gi1/0/1 Desg FWD".to_string(),
                "Te1/1/3 Altn BLK".to_string(),
                "Po1 Root FWD".to_string(),
            ],
        )]
    );
    let tree = &d.details.spanning_tree[0];
    assert_eq!(tree.vlan, Some(10));
    assert_eq!(tree.root_bridge.as_deref(), Some("0200.5e00.0001"));
    assert_eq!(tree.bridge_address.as_deref(), Some("0200.5e00.0021"));
    // The root's priority is the root summary's, not this bridge's own.
    assert_eq!(tree.root_priority, Some(24586));
    assert_eq!(tree.ports[1].cost, Some(2));
    assert_eq!(held_back(&d), vec!["Te1/1/3"]);
}

/// The root of a tree is the bridge whose own address is the root's, and
/// where no row gives its own address, the one that pays nothing to reach
/// the root and has no port towards it.
#[test]
fn the_root_is_known_by_its_address_or_by_its_cost() {
    let by_address = one(
        "dist-a",
        "cisco_ios",
        vec![(
            "stp",
            vec![row(
                "show_spanning_tree_detail",
                &[
                    ("instance", "VLAN0020"),
                    ("interface", "TwentyFiveGigE1/0/1"),
                    ("role", "designated"),
                    ("state", "forwarding"),
                    ("bridge_prio", "24596"),
                    ("root_bridge", "0200.5e00.0011"),
                ],
                json!({"bridge_mac": "0200.5e00.0011"}),
            )],
        )],
    );
    assert_eq!(
        trees(&by_address),
        vec![(
            "VLAN0020".to_string(),
            true,
            None,
            vec!["Twe1/0/1 Desg FWD".to_string()]
        )]
    );
    assert_eq!(
        by_address.details.spanning_tree[0].root_priority,
        Some(24596)
    );
    let by_cost = one(
        "dist-b",
        "cisco_ios",
        vec![(
            "stp",
            vec![row(
                "show_spanning_tree_root",
                &[
                    ("instance", "VLAN0020"),
                    ("root_bridge", "0200.5e00.0012"),
                    ("bridge_prio", "24596"),
                ],
                json!({"root_cost": "0", "root_port": ""}),
            )],
        )],
    );
    assert!(by_cost.details.spanning_tree[0].is_root);
    let not_root = one(
        "dist-c",
        "cisco_ios",
        vec![(
            "stp",
            vec![row(
                "show_spanning_tree_root",
                &[
                    ("instance", "VLAN0020"),
                    ("root_bridge", "0200.5e00.0012"),
                    ("root_port", "Twe1/0/23"),
                    ("bridge_prio", "24596"),
                ],
                json!({"root_cost": "800"}),
            )],
        )],
    );
    assert!(!not_root.details.spanning_tree[0].is_root);
    assert_eq!(
        not_root.details.spanning_tree[0].root_port.as_deref(),
        Some("TwentyFiveGigE1/0/23")
    );
}

/// Comware and VRP name one tree `CIST` and answer in whole words;
/// `discarding` on an alternate port is a port held back.
#[test]
fn comware_s_alternate_port_is_held_back() {
    let port = |name: &str, role: &str, state: &str| {
        row(
            "display_stp",
            &[
                ("instance", "CIST"),
                ("interface", name),
                ("role", role),
                ("state", state),
                ("bridge_prio", "32768"),
                ("root_bridge", "0200-5e00-0101"),
                ("cost", "2000"),
            ],
            json!({"bridge_mac": "0200-5e00-0102"}),
        )
    };
    let d = one(
        "cw-a",
        "hpe_comware",
        vec![(
            "stp",
            vec![
                port("GigabitEthernet1/0/1", "designated", "forwarding"),
                port("Ten-GigabitEthernet1/0/49", "root", "forwarding"),
                port("Ten-GigabitEthernet1/0/50", "alternate", "discarding"),
            ],
        )],
    );
    assert_eq!(
        trees(&d),
        vec![(
            "CIST".to_string(),
            false,
            None,
            vec![
                "Gi1/0/1 Desg FWD".to_string(),
                "Ten-GigabitEthernet1/0/49 Root FWD".to_string(),
                "Ten-GigabitEthernet1/0/50 Altn BLK".to_string(),
            ],
        )]
    );
    assert_eq!(d.details.spanning_tree[0].vlan, None);
    assert_eq!(
        d.details.spanning_tree[0].root_bridge.as_deref(),
        Some("0200.5e00.0101")
    );
    assert_eq!(held_back(&d), vec!["Ten-GigabitEthernet1/0/50"]);
}

/// NX-OS's JSON keeps a tree's ports inside the tree's own row, one object
/// or a list of them, and says the root in words; the detail's rows name
/// the same tree `VLAN0020`.
#[test]
fn nx_os_s_ports_inside_the_tree_s_row_are_its_ports() {
    let tree = |id: u32, root_port: &str, ports: Value| {
        row(
            "show_spanning_tree",
            &[("bridge_prio", "32788"), ("root_port", root_port)],
            json!({
                "tree_id": id,
                "tree_designated_root": "0200.5e00.0201",
                "tree_designated_root_priority": 24596,
                "bridge_mac": "0200.5e00.0202",
                "stp_protocol": "rstp",
                "table_port": {"ROW_port": ports},
            }),
        )
    };
    let d = one(
        "nx-a",
        "cisco_nxos",
        vec![(
            "stp",
            vec![
                tree(
                    20,
                    "port-channel1",
                    json!([
                        {"if_index": "port-channel1", "port_role": "root", "port_state": "forwarding", "port_cost": 1},
                        {"if_index": "Ethernet1/5", "port_role": "alternate", "port_state": "blocking", "port_cost": 2},
                    ]),
                ),
                tree(
                    30,
                    "port-channel1",
                    json!({"if_index": "port-channel1", "port_role": "root", "port_state": "forwarding", "port_cost": 1}),
                ),
                row(
                    "show_spanning_tree_detail",
                    &[
                        ("instance", "VLAN0020"),
                        ("interface", "Ethernet1/5"),
                        ("role", "alternate"),
                        ("state", "blocking"),
                    ],
                    json!({"bridge_mac": "0200.5e00.0202"}),
                ),
            ],
        )],
    );
    assert_eq!(
        trees(&d),
        vec![
            (
                "VLAN0020".to_string(),
                false,
                Some("Port-channel1".to_string()),
                vec!["Po1 Root FWD".to_string(), "Eth1/5 Altn BLK".to_string()],
            ),
            (
                "VLAN0030".to_string(),
                false,
                Some("Port-channel1".to_string()),
                vec!["Po1 Root FWD".to_string()],
            ),
        ]
    );
    assert_eq!(d.details.spanning_tree[0].root_priority, Some(24596));
    assert_eq!(held_back(&d), vec!["Eth1/5"]);

    let root = one(
        "nx-b",
        "cisco_nxos",
        vec![(
            "stp",
            vec![tree(
                100,
                "This bridge is the root",
                json!({"if_index": "Ethernet1/1", "port_role": "designated", "port_state": "forwarding", "port_cost": 1}),
            )],
        )],
    );
    assert_eq!(
        trees(&root),
        vec![(
            "VLAN0100".to_string(),
            true,
            None,
            vec!["Eth1/1 Desg FWD".to_string()]
        )]
    );
}

/// Junos prints a role and a state in short forms, EOS names an MST
/// instance and answers in whole words, Onyx capitalises them: each
/// alternate or discarding port is held back.
#[test]
fn every_platform_s_words_for_a_port_held_back_are_read() {
    let junos = one(
        "ex-a",
        "juniper_junos",
        vec![(
            "stp",
            vec![
                row(
                    "show_spanning_tree_bridge",
                    &[("instance", "0"), ("root_port", "ge-0/0/0")],
                    json!({
                        "protocol": "RSTP",
                        "root_bridge": "02:00:5e:00:03:01",
                        "bridge_mac": "02:00:5e:00:03:02",
                        "root_bridge_priority": "4096",
                    }),
                ),
                row(
                    "show_spanning_tree_interface",
                    &[
                        ("instance", "0"),
                        ("interface", "ge-0/0/0"),
                        ("role", "ROOT"),
                        ("state", "FWD"),
                        ("cost", "20000"),
                    ],
                    json!({}),
                ),
                row(
                    "show_spanning_tree_interface",
                    &[
                        ("instance", "0"),
                        ("interface", "ge-0/0/1"),
                        ("role", "ALT"),
                        ("state", "BLK"),
                        ("cost", "20000"),
                    ],
                    json!({}),
                ),
                row(
                    "show_spanning_tree_interface",
                    &[
                        ("instance", "0"),
                        ("interface", "ge-0/0/2"),
                        ("role", "DESG"),
                        ("state", "FWD"),
                    ],
                    json!({}),
                ),
                row(
                    "show_spanning_tree_interface",
                    &[
                        ("instance", "0"),
                        ("interface", "ge-0/0/3"),
                        ("role", "DIS"),
                        ("state", "BLK"),
                    ],
                    json!({}),
                ),
            ],
        )],
    );
    assert_eq!(
        trees(&junos),
        vec![(
            "0".to_string(),
            false,
            Some("ge-0/0/0".to_string()),
            vec![
                "ge-0/0/0 Root FWD".to_string(),
                "ge-0/0/1 Altn BLK".to_string(),
                "ge-0/0/2 Desg FWD".to_string(),
            ],
        )]
    );
    assert_eq!(junos.details.spanning_tree[0].root_priority, Some(4096));
    assert_eq!(held_back(&junos), vec!["ge-0/0/1"]);

    let eos = one(
        "eos-a",
        "arista_eos",
        vec![(
            "stp",
            vec![
                row(
                    "show_spanning_tree",
                    &[
                        ("instance", "MST0"),
                        ("interface", "Ethernet1"),
                        ("role", "root"),
                        ("state", "forwarding"),
                        ("root_bridge", "0200.5e00.0401"),
                    ],
                    json!({"protocol": "mstp", "bridge_mac": "0200.5e00.0402"}),
                ),
                row(
                    "show_spanning_tree",
                    &[
                        ("instance", "MST0"),
                        ("interface", "Ethernet2"),
                        ("role", "alternate"),
                        ("state", "discarding"),
                        ("root_bridge", "0200.5e00.0401"),
                    ],
                    json!({"protocol": "mstp", "bridge_mac": "0200.5e00.0402"}),
                ),
            ],
        )],
    );
    assert_eq!(eos.details.spanning_tree[0].instance, "MST0");
    assert_eq!(eos.details.spanning_tree[0].vlan, None);
    assert_eq!(held_back(&eos), vec!["Eth2"]);

    let onyx = one(
        "onyx-a",
        "onyx",
        vec![(
            "stp",
            vec![row(
                "show_spanning_tree",
                &[
                    ("instance", "rst"),
                    ("interface", "Eth1/2"),
                    ("role", "Alternate"),
                    ("state", "Discarding"),
                ],
                json!({}),
            )],
        )],
    );
    assert_eq!(held_back(&onyx), vec!["Eth1/2"]);
}

/// A FortiSwitch lists every port, the ones that are down as `disabled`
/// and `discarding`: a port that takes no part in the tree holds nothing
/// back, and the alternate uplink does.
#[test]
fn a_port_with_no_part_in_the_tree_holds_nothing_back() {
    let port = |name: &str, role: &str, state: &str| {
        row(
            "diagnose_stp_instance_list",
            &[
                ("instance", "0"),
                ("interface", name),
                ("role", role),
                ("state", state),
                ("root_bridge", "02:00:5e:00:05:01"),
                ("root_port", "port49"),
                ("bridge_prio", "32768"),
            ],
            json!({"bridge_mac": "02:00:5e:00:05:02", "root_cost": "2000"}),
        )
    };
    let d = one(
        "fsw-a",
        "fortiswitch",
        vec![(
            "stp",
            vec![
                port("port1", "designated", "forwarding"),
                port("port2", "disabled", "discarding"),
                port("port3", "disabled", "discarding"),
                port("port49", "root", "forwarding"),
                port("port50", "alternate", "discarding"),
            ],
        )],
    );
    assert_eq!(
        trees(&d),
        vec![(
            "0".to_string(),
            false,
            Some("port49".to_string()),
            vec![
                "port1 Desg FWD".to_string(),
                "port49 Root FWD".to_string(),
                "port50 Altn BLK".to_string(),
            ],
        )]
    );
    assert_eq!(held_back(&d), vec!["port50"]);
}

/// A port table that names no tree cannot be told apart beside rows that
/// do (IOS's port table under MST, beside the detail's `MST0`): its ports
/// are left to the rows that name one.
#[test]
fn ports_of_no_named_tree_are_left_to_the_rows_that_name_one() {
    let d = one(
        "mst-a",
        "cisco_ios",
        vec![(
            "stp",
            vec![
                row(
                    "show_spanning_tree",
                    &[("interface", "Gi1/0/1"), ("role", "Desg"), ("state", "FWD")],
                    json!({}),
                ),
                row(
                    "show_spanning_tree_detail",
                    &[
                        ("instance", "MST0"),
                        ("interface", "GigabitEthernet1/0/1"),
                        ("role", "designated"),
                        ("state", "forwarding"),
                    ],
                    json!({}),
                ),
                row(
                    "show_spanning_tree_detail",
                    &[
                        ("instance", "MST1"),
                        ("interface", "GigabitEthernet1/0/2"),
                        ("role", "alternate"),
                        ("state", "blocking"),
                    ],
                    json!({}),
                ),
            ],
        )],
    );
    assert_eq!(
        trees(&d),
        vec![
            (
                "MST0".to_string(),
                false,
                None,
                vec!["Gi1/0/1 Desg FWD".to_string()]
            ),
            (
                "MST1".to_string(),
                false,
                None,
                vec!["Gi1/0/2 Altn BLK".to_string()]
            ),
        ]
    );
}

/// Two boxes that answer spanning tree as one bridge (a pair with one
/// bridge ID) each keep their trees, and neither is known by the address
/// they share; a bridge's own address is kept.
#[test]
fn a_bridge_address_two_boxes_share_names_neither() {
    let tree = |bridge: &str| {
        (
            "stp",
            vec![row(
                "show_spanning_tree_detail",
                &[
                    ("instance", "VLAN0010"),
                    ("interface", "Ethernet1/1"),
                    ("role", "designated"),
                    ("state", "forwarding"),
                ],
                json!({"bridge_mac": bridge}),
            )],
        )
    };
    let devices = [
        device(
            "pair-a",
            "cisco_nxos",
            Some("switch"),
            vec![tree("0200.5e00.0601")],
        ),
        device(
            "pair-b",
            "cisco_nxos",
            Some("switch"),
            vec![tree("0200.5e00.0601")],
        ),
        device(
            "alone",
            "cisco_nxos",
            Some("switch"),
            vec![tree("0200.5e00.0603")],
        ),
    ];
    for id in ["pair-a", "pair-b"] {
        let d = seen(&devices, id);
        assert_eq!(d.details.spanning_tree.len(), 1, "{id}");
        assert_eq!(d.details.spanning_tree[0].bridge_address, None, "{id}");
    }
    assert_eq!(
        seen(&devices, "alone").details.spanning_tree[0]
            .bridge_address
            .as_deref(),
        Some("0200.5e00.0603")
    );
}

/// A trunk whose list was read and names no VLAN carries nothing, and says
/// so: an empty list alone is one that was not read. A bundle's member,
/// allowed VLANs and forwarding none of its own, is no such trunk.
#[test]
fn a_trunk_that_carries_nothing_is_told_from_one_whose_list_was_not_read() {
    let status = |port: &str| {
        row(
            "show_interfaces_status",
            &[("name", port), ("admin", "connected"), ("vlan", "trunk")],
            json!({}),
        )
    };
    let trunk = |port: &str, lists: &[(&str, &str)]| {
        let mut cols = vec![("interface", port), ("status", "trunking")];
        cols.extend(lists);
        row("show_interfaces_trunk", &cols, json!({}))
    };
    let d = one(
        "dist-c",
        "cisco_ios",
        vec![
            (
                "interface",
                ["Po14", "Po15", "Po16", "Te1/0/1", "Te1/0/2"]
                    .map(status)
                    .to_vec(),
            ),
            (
                "trunk",
                vec![
                    trunk(
                        "Po14",
                        &[("allowed_vlans", "none"), ("active_vlans", "none")],
                    ),
                    trunk("Po15", &[("allowed_vlans", "30"), ("active_vlans", "30")]),
                    // The one VLAN it is allowed is not on the switch.
                    trunk("Po16", &[("allowed_vlans", "77"), ("active_vlans", "none")]),
                    trunk(
                        "Te1/0/1",
                        &[("allowed_vlans", "30"), ("active_vlans", "none")],
                    ),
                ],
            ),
            (
                "vlan",
                vec![row(
                    "show_vlan_brief",
                    &[("vlan_id", "30"), ("name", "LAB"), ("state", "active")],
                    json!({}),
                )],
            ),
        ],
    );
    let said: Vec<(&str, Vec<u16>, bool)> = d
        .details
        .port_vlans
        .iter()
        .map(|p| (p.port.as_str(), p.trunk_vlans.clone(), p.carries_none))
        .collect();
    assert_eq!(
        said,
        vec![
            ("Po14", vec![], true),
            ("Po15", vec![30], false),
            ("Po16", vec![], true),
            ("Te1/0/1", vec![], false),
            ("Te1/0/2", vec![], false),
        ]
    );
}

/// What others say of a device is not its own word: one that named nothing
/// over CDP or LLDP says so, whatever its cables are drawn from.
#[test]
fn a_device_that_names_no_neighbour_says_so() {
    let heard = |peer: &str| {
        vec![(
            "neighbor",
            vec![row(
                "show_cdp_neighbors_detail",
                &[
                    ("local_if", "Gi1/0/1"),
                    ("rem_sysname", peer),
                    ("rem_port", "Gi1/0/2"),
                ],
                json!({}),
            )],
        )]
    };
    let devices = [
        device("sw-n1", "cisco_ios", None, heard("SW-N2")),
        device("sw-n2", "cisco_ios", None, vec![]),
    ];
    let [n1, n2] = ["sw-n1", "sw-n2"].map(|d| seen(&devices, d));
    assert_eq!((n1.neighbors.len(), n2.neighbors.len()), (1, 1));
    assert_eq!(
        (n1.details.names_no_neighbour, n2.details.names_no_neighbour),
        (false, true)
    );
}

/// A status listing, a switchport listing and the trunk table about the
/// same ports are one list of ports: each with its link's state, its mode
/// and VLANs, under the short name the view writes a neighbour's port by.
#[test]
fn an_ios_switch_s_ports_have_their_state_and_their_vlan_mode() {
    let status = |port: &str, state: &str, vlan: &str, descr: &str| {
        row(
            "show_interfaces_status",
            &[
                ("name", port),
                ("admin", state),
                ("vlan", vlan),
                ("duplex", "a-full"),
                ("speed", "a-1000"),
                ("mode", "10/100/1000BaseTX"),
            ],
            json!({"name": descr, "fc_mode": ""}),
        )
    };
    let switchport = |port: &str, mode: &str, admin: &str, vlan: &str, allowed: Value| {
        row(
            "show_interfaces_switchport",
            &[("name", port), ("mode", mode), ("vlan", vlan)],
            json!({"admin_mode": admin, "native_vlan": "1", "switchport": "Enabled", "trunking_vlans": allowed}),
        )
    };
    let d = one(
        "acc-b",
        "cisco_ios",
        vec![
            (
                "interface",
                vec![
                    row(
                        "show_ip_interface_brief",
                        &[("name", "Vlan99"), ("admin", "up")],
                        json!({"proto": "up"}),
                    ),
                    row(
                        "show_interfaces_description",
                        &[
                            ("name", "Gi1/0/1"),
                            ("admin", "up"),
                            ("oper", "up"),
                            ("descr", "DESK-1"),
                        ],
                        json!({}),
                    ),
                    status("Gi1/0/1", "connected", "10", "DESK-1"),
                    status("Gi1/0/2", "notconnect", "10", ""),
                    status("Gi1/0/3", "disabled", "1", ""),
                    status("Gi1/0/4", "err-disabled", "10", "DESK-4"),
                    status("Te1/1/1", "connected", "trunk", "UPLINK-A"),
                    status("Te1/1/2", "connected", "trunk", "UPLINK-B"),
                    status("Te1/1/4", "connected", "routed", ""),
                    switchport(
                        "Gi1/0/1",
                        "static access",
                        "static access",
                        "10",
                        json!(["ALL"]),
                    ),
                    switchport("Gi1/0/2", "down", "static access", "10", json!(["ALL"])),
                    switchport("Gi1/0/3", "down", "dynamic auto", "1", json!(["ALL"])),
                    switchport("Te1/1/1", "trunk", "trunk", "1", json!(["10", "20", "99"])),
                    row(
                        "show_interfaces",
                        &[
                            ("name", "TenGigabitEthernet1/1/1"),
                            ("admin", "up"),
                            ("duplex", "Full-duplex"),
                            ("speed", "10Gb/s"),
                            ("descr", "UPLINK-A"),
                        ],
                        json!({}),
                    ),
                ],
            ),
            (
                "trunk",
                vec![row(
                    "show_interfaces_trunk",
                    &[
                        ("interface", "Te1/1/1"),
                        ("status", "trunking"),
                        ("native_vlan", "99"),
                        ("allowed_vlans", "10,20,99"),
                        ("active_vlans", "10,20"),
                    ],
                    json!({}),
                )],
            ),
            (
                "vlan",
                vec![
                    row(
                        "show_vlan_brief",
                        &[
                            ("vlan_id", "10"),
                            ("name", "DESKS"),
                            ("state", "active"),
                            ("ports", "Gi1/0/1, Gi1/0/2, Gi1/0/4"),
                        ],
                        json!({}),
                    ),
                    row(
                        "show_vlan_brief",
                        &[("vlan_id", "20"), ("name", "VOICE"), ("state", "active")],
                        json!({"interfaces": []}),
                    ),
                    // A switchport row the same command feeds this table: no VLAN.
                    row(
                        "show_interfaces_switchport",
                        &[],
                        json!({"interface": "Gi1/0/1", "access_vlan": "10"}),
                    ),
                ],
            ),
        ],
    );
    let ports: Vec<String> = d
        .details
        .ports
        .iter()
        .map(|p| format!("{} {} {}", p.port, p.status, p.vlan))
        .collect();
    assert_eq!(
        ports,
        vec![
            "Gi1/0/1 connected 10",
            "Gi1/0/2 notconnect 10",
            "Gi1/0/3 disabled 1",
            "Gi1/0/4 err-disabled 10",
            "Te1/1/1 connected trunk",
            "Te1/1/2 connected trunk",
            "Te1/1/4 connected routed",
        ]
    );
    let first = &d.details.ports[0];
    assert_eq!(
        (
            first.description.as_str(),
            first.duplex.as_str(),
            first.speed.as_str(),
            first.media.as_str()
        ),
        ("DESK-1", "a-full", "a-1000", "10/100/1000BaseTX")
    );
    let modes: Vec<String> = d
        .details
        .port_vlans
        .iter()
        .map(|p| format!("{} {} {:?} {:?}", p.port, p.mode, p.vlan, p.trunk_vlans))
        .collect();
    assert_eq!(
        modes,
        vec![
            "Gi1/0/1 access Some(10) []",
            // Set to access and down: still an access port.
            "Gi1/0/2 access Some(10) []",
            // The trunk table's native VLAN and the VLANs active on it.
            "Te1/1/1 trunk Some(99) [10, 20]",
            // Nothing but the status listing describes these.
            "Gi1/0/3 access Some(1) []",
            "Gi1/0/4 access Some(10) []",
            "Te1/1/2 trunk None []",
            "Te1/1/4 routed None []",
        ]
    );
    let vlans: Vec<(u16, &str, usize)> = d
        .details
        .vlans
        .iter()
        .map(|v| (v.id, v.name.as_str(), v.ports.len()))
        .collect();
    assert_eq!(vlans, vec![(10, "DESKS", 3), (20, "VOICE", 0)]);
}

/// A trunk table that gives every port a native VLAN and an allowed list,
/// with no word on whether it trunks (a FortiSwitch's), makes no port a
/// trunk: the mode is the one the device states, and the table says what a
/// trunk carries.
#[test]
fn a_port_is_a_trunk_only_where_the_device_says_so() {
    let port = |name: &str, mode: &str, vlan: &str| {
        row(
            "show_switch_interface",
            &[("name", name), ("mode", mode), ("vlan", vlan)],
            json!({}),
        )
    };
    let carries = |name: &str, native: &str, allowed: &str| {
        row(
            "show_switch_interface",
            &[
                ("interface", name),
                ("native_vlan", native),
                ("allowed_vlans", allowed),
            ],
            json!({}),
        )
    };
    let d = one(
        "fsw-b",
        "fortiswitch",
        vec![
            (
                "ip_address",
                vec![row(
                    "show_system_interface",
                    &[("interface", "internal"), ("ip", "192.0.2.77/24")],
                    json!({}),
                )],
            ),
            (
                "interface",
                vec![
                    // The switch's own port to its processor: it holds the
                    // switch's address and is listed with allowed VLANs.
                    row(
                        "get_switch_physical_port",
                        &[("name", "internal"), ("oper", "up")],
                        json!({}),
                    ),
                    port("internal", "trunk", "1"),
                    row(
                        "get_switch_physical_port",
                        &[
                            ("name", "port1"),
                            ("admin", "up"),
                            ("oper", "up"),
                            ("speed", "1000"),
                            ("duplex", "full"),
                        ],
                        json!({}),
                    ),
                    row(
                        "get_switch_physical_port",
                        &[("name", "port2"), ("admin", "up"), ("oper", "down")],
                        json!({}),
                    ),
                    row(
                        "get_switch_physical_port",
                        &[("name", "port49"), ("admin", "up"), ("oper", "up")],
                        json!({}),
                    ),
                    port("port1", "access", "10"),
                    port("port2", "access", "1"),
                    port("port49", "trunk", "99"),
                ],
            ),
            (
                "trunk",
                vec![
                    carries("internal", "1", "10,99"),
                    carries("port1", "10", "10"),
                    carries("port2", "1", "1"),
                    carries("port49", "99", "10,20,99"),
                ],
            ),
        ],
    );
    let modes: Vec<String> = d
        .details
        .port_vlans
        .iter()
        .map(|p| format!("{} {} {:?} {:?}", p.port, p.mode, p.vlan, p.trunk_vlans))
        .collect();
    assert_eq!(
        modes,
        vec![
            // A port with an address of the device's own is routed.
            "internal routed None []",
            "port1 access Some(10) []",
            "port2 access Some(1) []",
            "port49 trunk Some(99) [10, 20, 99]",
        ]
    );
    let ports: Vec<String> = d
        .details
        .ports
        .iter()
        .map(|p| format!("{} {} {}", p.port, p.status, p.vlan))
        .collect();
    assert_eq!(
        ports,
        vec![
            "internal connected routed",
            "port1 connected 10",
            "port2 notconnect 1",
            "port49 connected trunk"
        ]
    );
}

/// How long a device has been up is read from its own row, in the words
/// its platform writes it in.
#[test]
fn a_device_s_uptime_is_read_from_its_own_row() {
    let up = |os: &str, cols: &[(&str, &str)], extra: Value| {
        one(
            "up-a",
            os,
            vec![("device", vec![row("show_version", cols, extra)])],
        )
        .details
        .uptime_seconds
    };
    assert_eq!(
        up(
            "cisco_ios",
            &[("uptime", "8 weeks, 2 days, 2 hours, 8 minutes")],
            json!({})
        ),
        Some(8 * 7 * 86_400 + 2 * 86_400 + 2 * 3_600 + 8 * 60)
    );
    // NX-OS: the days are the column, the rest beside it.
    assert_eq!(
        up(
            "cisco_nxos",
            &[("uptime", "41")],
            json!({"kern_uptm_hrs": 2, "kern_uptm_mins": 11, "kern_uptm_secs": 5})
        ),
        Some(41 * 86_400 + 2 * 3_600 + 11 * 60 + 5)
    );
    // A template that reads the parts apart, each as a one-item list.
    assert_eq!(
        up(
            "ruckus_icx",
            &[],
            json!({"uptime_days": ["3"], "uptime_hours": ["4"], "uptime_minutes": ["21"], "uptime_seconds": ["7"]})
        ),
        Some(3 * 86_400 + 4 * 3_600 + 21 * 60 + 7)
    );
    assert_eq!(up("cisco_ios", &[], json!({})), None);
}

/// Each interface's error counters are read from the row that counts
/// them, under the names each platform's parser gives them, the port in
/// the device's own long form; a row that counts nothing is no counter.
#[test]
fn an_interface_s_error_counters_are_read_in_each_platform_s_names() {
    let ios = one(
        "cnt-a",
        "cisco_ios",
        vec![(
            "interface",
            vec![
                row(
                    "show_interfaces_status",
                    &[("name", "Gi1/0/1"), ("admin", "connected"), ("vlan", "10")],
                    json!({}),
                ),
                row(
                    "show_interfaces",
                    &[
                        ("name", "GigabitEthernet1/0/1"),
                        ("admin", "up"),
                        ("duplex", "Full-duplex"),
                        ("speed", "1000Mb/s"),
                    ],
                    json!({"input_errors": "12", "crc": "7", "output_errors": "0", "queue_output_drops": "1,038"}),
                ),
                row(
                    "show_interfaces",
                    &[("name", "Vlan10"), ("admin", "up")],
                    json!({"input_errors": "0", "crc": "0", "output_errors": "0"}),
                ),
            ],
        )],
    );
    let counted: Vec<_> = ios
        .details
        .counters
        .iter()
        .map(|c| {
            (
                c.port.as_str(),
                c.input_errors,
                c.crc,
                c.output_errors,
                c.output_drops,
                c.duplex_speed.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        counted,
        vec![
            (
                "GigabitEthernet1/0/1",
                12,
                7,
                0,
                1038,
                Some("Full-duplex, 1000Mb/s")
            ),
            ("Vlan10", 0, 0, 0, 0, None),
        ]
    );
    assert!(ios.details.counters[0].has_errors());

    let nxos = one(
        "cnt-b",
        "cisco_nxos",
        vec![(
            "interface",
            vec![row(
                "show_interface",
                &[("name", "Ethernet1/5"), ("admin", "up")],
                json!({"eth_inerr": 3, "eth_crc": 2, "eth_outerr": 1, "eth_coll": 4, "eth_reset_cntr": 5, "eth_outdiscard": 6}),
            )],
        )],
    );
    let c = &nxos.details.counters[0];
    assert_eq!(
        (
            c.port.as_str(),
            c.input_errors,
            c.crc,
            c.output_errors,
            c.collisions,
            c.resets,
            c.output_drops
        ),
        ("Ethernet1/5", 3, 2, 1, 4, 5, 6)
    );
}

/// A box nothing names as anything, which runs spanning tree on its ports,
/// has ports in access or trunk mode or learns addresses in a forwarding
/// table, is a switch; one that does none of it stays unknown, and a role
/// the run gave a box is kept.
#[test]
fn a_box_that_bridges_is_a_switch_where_nothing_else_says() {
    let stp = (
        "stp",
        vec![row(
            "display_stp",
            &[
                ("instance", "CIST"),
                ("interface", "GigabitEthernet1/0/1"),
                ("role", "designated"),
                ("state", "forwarding"),
            ],
            json!({}),
        )],
    );
    let learned = (
        "mac_table",
        vec![row(
            "show_mac_address",
            &[
                ("mac", "0200.5e00.0a01"),
                ("interface", "5"),
                ("vlan", "10"),
            ],
            json!({}),
        )],
    );
    let class = |d: DeviceIn| {
        let id = d.device_id.clone();
        seen(&[d], &id).class
    };
    assert_eq!(
        class(device("cw-b", "hpe_comware", None, vec![stp.clone()])),
        DeviceClass::Switch
    );
    assert_eq!(
        class(device("sw-b", "aoss", None, vec![learned.clone()])),
        DeviceClass::Switch
    );
    assert_eq!(
        class(device("box-b", "hpe_comware", None, vec![])),
        DeviceClass::Unknown
    );
    assert_eq!(
        class(device("fw-b", "fortios", Some("firewall"), vec![learned])),
        DeviceClass::Firewall
    );
    assert_eq!(
        class(device("rtr-b", "cisco_ios", Some("router"), vec![stp])),
        DeviceClass::Router
    );
}

/// A router with a switch module, or a few switch ports beside its own,
/// runs spanning tree on them and holds VLANs. Where its model names no
/// kind and nothing hints a role, the line it has that is not Ethernet says
/// that it is a router; with Ethernet alone the same tables are a switch's.
#[test]
fn a_router_with_switch_ports_is_not_drawn_as_a_switch() {
    let stp = (
        "stp",
        vec![row(
            "show_spanning_tree",
            &[
                ("instance", "1"),
                ("interface", "FastEthernet0/1/0"),
                ("role", "designated"),
                ("state", "forwarding"),
            ],
            json!({}),
        )],
    );
    let class = |ports: &[&str], switching: bool| {
        let interfaces = ports
            .iter()
            .map(|p| row("show_interfaces", &[("name", p), ("oper", "up")], json!({})))
            .collect();
        let mut tables = vec![("interface", interfaces)];
        if switching {
            tables.push(stp.clone());
        }
        seen(&[device("br-1", "cisco_ios", None, tables)], "br-1").class
    };
    for line in ["Serial0/0/0", "Dialer1", "Cellular0", "ATM0/1/0", "BRI0"] {
        assert_eq!(
            class(&["GigabitEthernet0/0", "FastEthernet0/1/0", line], true),
            DeviceClass::Router,
            "{line}"
        );
    }
    assert_eq!(
        class(&["GigabitEthernet0/0", "FastEthernet0/1/0"], true),
        DeviceClass::Switch
    );
    // The line alone is not asked where nothing says the box switches.
    assert_eq!(
        class(&["GigabitEthernet0/0", "Serial0/0/0"], false),
        DeviceClass::Unknown
    );
}

/// A forwarding table alone does not make a switch of a box that routes:
/// a router bridges its LAN ports too, and learns the hosts there. With a
/// neighbour of a routing protocol, a route that is neither one of its own
/// subnets nor the default, or an address on each of two interfaces it has
/// resolved a neighbour on, the table says nothing of what the box is and
/// it stays unknown. A switch's out-of-band port, or an address left on an
/// interface it reaches nothing by, is no second subnet. A box that runs
/// spanning tree on its ports or has ports in access or trunk mode is a
/// switch whether it routes or not: a layer-3 switch does both.
#[test]
fn a_box_that_routes_is_no_switch_by_its_forwarding_table_alone() {
    let learned = (
        "mac_table",
        vec![row(
            "interface_bridge_host_print",
            &[
                ("mac", "02:00:5e:00:0a:01"),
                ("interface", "ether3"),
                ("vlan", "1"),
            ],
            json!({}),
        )],
    );
    let address = |iface: &str, ip: &str| {
        row(
            "ip_address_print",
            &[("interface", iface), ("ip", ip), ("prefixlen", "24")],
            json!({}),
        )
    };
    let lan = ("ip_address", vec![address("bridge1", "192.0.2.1")]);
    let class = |tables: Vec<(&str, Vec<Row>)>| {
        seen(&[device("mt-b", "mikrotik_routeros", None, tables)], "mt-b").class
    };
    // One address and the hosts it learned: a switch.
    assert_eq!(
        class(vec![learned.clone(), lan.clone()]),
        DeviceClass::Switch
    );
    // A neighbour of a routing protocol.
    let ospf = (
        "routing_neighbor",
        vec![row(
            "routing_ospf_neighbor_print",
            &[
                ("proto", "ospf"),
                ("neighbor_id", "198.51.100.2"),
                ("neighbor_ip", "198.51.100.2"),
                ("interface", "ether2"),
                ("state", "Full"),
            ],
            json!({}),
        )],
    );
    assert_eq!(
        class(vec![learned.clone(), lan.clone(), ospf.clone()]),
        DeviceClass::Unknown
    );
    // A route to somewhere else that is not the default.
    let route = |prefix: &str, proto: &str, next_hop: &str| {
        row(
            "ip_route_print",
            &[("prefix", prefix), ("proto", proto), ("next_hop", next_hop)],
            json!({}),
        )
    };
    assert_eq!(
        class(vec![
            learned.clone(),
            lan.clone(),
            (
                "route",
                vec![
                    route("0.0.0.0/0", "static", "192.0.2.254"),
                    route("192.0.2.0/24", "connected", ""),
                    route("203.0.113.0/24", "static", "192.0.2.9"),
                ]
            )
        ]),
        DeviceClass::Unknown
    );
    // Its own subnet and a default route are what a switch has too.
    assert_eq!(
        class(vec![
            learned.clone(),
            lan.clone(),
            (
                "route",
                vec![
                    route("0.0.0.0/0", "static", "192.0.2.254"),
                    route("192.0.2.0/24", "connected", ""),
                ]
            )
        ]),
        DeviceClass::Switch
    );
    // An address on each of two interfaces, and a neighbour resolved on
    // each: it stands between two subnets.
    let two = (
        "ip_address",
        vec![
            address("bridge1", "192.0.2.1"),
            address("ether1", "198.51.100.1"),
        ],
    );
    let resolved = |iface: &str, ip: &str, mac: &str| {
        row(
            "ip_arp_print",
            &[("interface", iface), ("ip", ip), ("mac", mac)],
            json!({}),
        )
    };
    let host = resolved("bridge1", "192.0.2.20", "02:00:5e:00:0a:01");
    assert_eq!(
        class(vec![
            learned.clone(),
            two.clone(),
            (
                "arp",
                vec![
                    host.clone(),
                    resolved("ether1", "198.51.100.2", "02:00:5e:00:0b:02"),
                ]
            )
        ]),
        DeviceClass::Unknown
    );
    // A second address it reaches nothing by: left on a VLAN nobody is
    // in. Still a switch.
    assert_eq!(
        class(vec![
            learned.clone(),
            two.clone(),
            ("arp", vec![host.clone()])
        ]),
        DeviceClass::Switch
    );
    // Nor is its out-of-band port a second subnet, though its gateway
    // there is resolved.
    assert_eq!(
        class(vec![
            learned.clone(),
            (
                "ip_address",
                vec![
                    address("bridge1", "192.0.2.1"),
                    address("mgmt0", "198.51.100.1"),
                ]
            ),
            (
                "arp",
                vec![
                    host.clone(),
                    resolved("mgmt0", "198.51.100.2", "02:00:5e:00:0b:02"),
                ]
            )
        ]),
        DeviceClass::Switch
    );
    // Spanning tree on its ports: a switch, though it routes.
    let stp = (
        "stp",
        vec![row(
            "display_stp",
            &[
                ("instance", "CIST"),
                ("interface", "GigabitEthernet1/0/1"),
                ("role", "designated"),
                ("state", "forwarding"),
            ],
            json!({}),
        )],
    );
    assert_eq!(
        seen(
            &[device(
                "cw-r",
                "hpe_comware",
                None,
                vec![stp, ospf, learned]
            )],
            "cw-r"
        )
        .class,
        DeviceClass::Switch
    );
}

/// A switch that says it runs no spanning tree is told apart from one that
/// was not asked, and has no tree for it.
#[test]
fn a_switch_that_runs_no_spanning_tree_says_so() {
    let off = |rows: Vec<Row>| {
        let d = one("sw-1", "cisco_nxos", vec![("stp", rows)]);
        (d.details.spanning_tree_off, d.details.spanning_tree.len())
    };
    let none = || row("show_spanning_tree", &[], json!({"protocol": "none"}));
    let port = row(
        "show_spanning_tree",
        &[
            ("instance", "VLAN0010"),
            ("interface", "Ethernet1/1"),
            ("role", "Desg"),
            ("state", "FWD"),
        ],
        json!({}),
    );
    assert_eq!(off(vec![none(), none()]), (true, 0));
    assert_eq!(off(vec![]), (false, 0));
    // One command answered with a tree: it runs one.
    assert_eq!(off(vec![none(), port]), (false, 1));
}

/// Junos writes a routed port's address on its unit: the port is routed
/// whatever a VLAN listing says of it.
#[test]
fn an_address_on_a_junos_unit_makes_its_port_routed() {
    let d = one(
        "qfx-1",
        "juniper_junos",
        vec![
            (
                "interface",
                vec![
                    row(
                        "show_vlans",
                        &[("name", "et-0/0/1"), ("mode", "trunk")],
                        json!({}),
                    ),
                    row(
                        "show_vlans",
                        &[("name", "et-0/0/2"), ("mode", "trunk")],
                        json!({}),
                    ),
                ],
            ),
            (
                "ip_address",
                vec![
                    row(
                        "show_interfaces_terse",
                        &[("interface", "et-0/0/1.0"), ("ip", "192.0.2.129/31")],
                        json!({}),
                    ),
                    row(
                        "show_interfaces_terse",
                        &[("interface", "irb.2"), ("ip", "192.0.2.193/28")],
                        json!({}),
                    ),
                ],
            ),
        ],
    );
    let modes: Vec<(&str, &str)> = d
        .details
        .port_vlans
        .iter()
        .map(|p| (p.port.as_str(), p.mode.as_str()))
        .collect();
    assert_eq!(modes, vec![("et-0/0/1", "routed"), ("et-0/0/2", "trunk")]);
}

/// A release is written the one way both engines write it. IOS XR 7's
/// template reads its banner line to the end, `7.9.2 LNT`, where the other
/// engine reads the release alone: the word after it is no part of the
/// release, and the device is not one thing to one engine and another to
/// the other.
#[test]
fn a_collected_release_is_written_as_the_other_engine_writes_it() {
    let read = |os: &str, release: &str| {
        let d = device(
            "pe-9",
            os,
            Some("router"),
            vec![(
                "device",
                vec![row("show_version", &[("os_version", release)], json!({}))],
            )],
        );
        seen(&[d], "pe-9").version
    };
    assert_eq!(read("cisco_iosxr", "7.9.2 LNT").as_deref(), Some("7.9.2"));
    assert_eq!(
        read("cisco_iosxr", "7.9.2").as_deref(),
        corelens_discover::release::release_in("Cisco IOS XR Software, Version 7.9.2 LNT\n")
            .as_deref()
    );
    assert_eq!(
        read("cisco_nxos", "10.3(4a) [Maintenance Release]").as_deref(),
        Some("10.3(4a)")
    );
}
