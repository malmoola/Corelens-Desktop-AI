//! The two switches of a redundant pair are two devices, whatever they
//! share: a fabric extender cabled to both, a cable whose two ends give one
//! serial, a system MAC the pair is configured with, an address both hold.
//! Each has its own chassis serial and its own management address, and
//! each stays a node of its own with its own addresses, so what is asked
//! of one is not answered by the other.
//!
//! Every name, serial, MAC and address here is invented. The NX-OS replies
//! are written in the layout a Nexus answers `| json` with and are read the
//! way a collection reads them, through the catalog step for each command.

use std::collections::BTreeMap;
use std::path::PathBuf;

use corelens_catalog::schema::Catalog;
use corelens_topology::*;

const CORE_A: &str = "192.0.2.11";
const CORE_B: &str = "192.0.2.12";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// One NX-OS switch from its replies, each read through its catalog step.
fn nexus(id: &str, host: &str, replies: &[(&str, String)]) -> DeviceIn {
    let catalog: Catalog =
        corelens_catalog::load::load_file(&repo().join("resources/catalog/cisco_nxos.yaml"))
            .unwrap();
    let options = corelens_collect::RunOptions::default();
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (cmd, reply) in replies {
        let command = catalog
            .commands
            .iter()
            .find(|c| c.cmd == *cmd)
            .unwrap_or_else(|| panic!("no NX-OS catalog step sends `{cmd}`"));
        let read = corelens_collect::reply::rows_from_reply(
            &corelens_collect::reply::step_of(command),
            reply,
            &catalog,
            &options,
        );
        assert_eq!(read.outcome.status, "ok", "{cmd}: {:?}", read.outcome.error);
        for n in read.rows {
            tables.entry(n.table.clone()).or_default().push(Row {
                command: command.id.clone(),
                columns: n.columns,
                extra: n.extra,
                at: None,
            });
        }
    }
    DeviceIn {
        device_id: id.into(),
        host: host.into(),
        os: Some("cisco_nxos".into()),
        role: Some("switch".into()),
        prompt: String::new(),
        version_text: String::new(),
        tables,
    }
}

/// A fixed Nexus's replies: its own chassis, line card and power supplies,
/// and fabric extender 101 with the serials given, which is cabled to both
/// switches of the pair and so is in the inventory of both.
fn nexus_replies(
    name: &str,
    chassis: &str,
    psu: &str,
    mgmt: &str,
    svi: &str,
) -> Vec<(&'static str, String)> {
    let item = |item: &str, desc: &str, pid: &str, serial: &str| serde_json::json!({ "name": format!("\"{item}\""), "desc": format!("\"{desc}\""), "productid": pid, "vendorid": "V01", "serialnum": serial });
    let inventory = serde_json::json!({ "TABLE_inv": { "ROW_inv": [
        item("Chassis", "Nexus9000 C93180YC-FX Chassis", "N9K-C93180YC-FX", chassis),
        item("Slot 1", "48x10/25G/32G + 6x40/100G Ethernet/FC Module", "N9K-C93180YC-FX", chassis),
        item("Power Supply 1", "Nexus9000 C93180YC-FX Chassis Power Supply", "NXA-PAC-500W-PE", psu),
        item("Fan 1", "Nexus9000 C93180YC-FX Chassis Fan Module", "NXA-FAN-30CFM-B", "N/A"),
        item("FEX 101 CHASSIS", "N2K-C2248TP-E-1GE  CHASSIS", "N2K-C2248TP-E-1GE", "FAKEFEX0101"),
        item("FEX 101 Module 1", "Fabric Extender Module: 48x1GE, 4x10GE Supervisor", "N2K-C2248TP-E-1GE", "FAKEFEX0102"),
        item("FEX 101 Power Supply 1", "Fabric Extender AC power supply", "N2200-PAC-400W", "FAKEFEX0103"),
    ] } });
    let version = serde_json::json!({
        "kickstart_ver_str": "10.4(8)", "nxos_ver_str": "10.4(8)",
        "chassis_id": "Nexus9000 C93180YC-FX Chassis", "proc_board_id": chassis, "host_name": name,
    });
    let addresses = serde_json::json!({ "TABLE_intf": { "ROW_intf": [
        { "vrf-name-out": "default", "intf-name": "Vlan10", "proto-state": "up", "link-state": "up", "admin-state": "up", "prefix": svi, "ip-disabled": "FALSE" },
        { "vrf-name-out": "management", "intf-name": "mgmt0", "proto-state": "up", "link-state": "up", "admin-state": "up", "prefix": mgmt, "ip-disabled": "FALSE" },
    ] } });
    vec![
        ("show version", version.to_string()),
        (
            "show hostname",
            serde_json::json!({ "hostname": name }).to_string(),
        ),
        ("show inventory", inventory.to_string()),
        ("show ip interface brief vrf all", addresses.to_string()),
    ]
}

fn pair_with_a_shared_extender() -> Vec<DeviceIn> {
    vec![
        nexus(
            "core-a",
            CORE_A,
            &nexus_replies("core-a", "FAKECHASSA1", "FAKEPSUA001", CORE_A, "10.10.10.2"),
        ),
        nexus(
            "core-b",
            CORE_B,
            &nexus_replies("core-b", "FAKECHASSB1", "FAKEPSUB001", CORE_B, "10.10.10.3"),
        ),
    ]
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

fn device(id: &str, host: &str, os: &str, tables: Vec<(&str, Vec<Row>)>) -> DeviceIn {
    let mut t: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (name, rows) in tables {
        t.entry(name.to_string()).or_default().extend(rows);
    }
    DeviceIn {
        device_id: id.into(),
        host: host.into(),
        os: Some(os.into()),
        role: Some("switch".into()),
        prompt: String::new(),
        version_text: String::new(),
        tables: t,
    }
}

fn address(interface: &str, ip: &str) -> Row {
    row(
        "show_ip_interface_brief",
        &[("interface", interface), ("ip", ip), ("prefixlen", "24")],
    )
}

fn collected(g: &Graph) -> Vec<&Node> {
    g.nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Collected)
        .collect()
}

fn node<'a>(g: &'a Graph, name: &str) -> &'a Node {
    g.nodes
        .iter()
        .find(|n| n.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| {
            panic!(
                "no node {name}: {:?}",
                g.nodes
                    .iter()
                    .map(|n| (&n.name, &n.device_ids))
                    .collect::<Vec<_>>()
            )
        })
}

/// What each test asks of a pair: two collected nodes, each holding its
/// own collection and its own management address and not its peer's.
fn assert_two_switches(g: &Graph, a: (&str, &str, &str), b: (&str, &str, &str)) {
    assert_eq!(
        collected(g).len(),
        2,
        "the pair is two devices: {:?}",
        g.nodes
            .iter()
            .map(|n| (&n.name, &n.device_ids, &n.serials))
            .collect::<Vec<_>>()
    );
    for ((name, id, mgmt), (_, _, peer_mgmt)) in [(a, b), (b, a)] {
        let n = node(g, name);
        assert_eq!(n.device_ids, vec![id.to_string()], "{name}");
        assert_eq!(n.mgmt_ip.as_deref(), Some(mgmt), "{name}");
        assert!(
            !n.addresses.iter().any(|(ip, _, _, _)| ip == peer_mgmt),
            "{name} holds its peer's management address {peer_mgmt}: {:?}",
            n.addresses
        );
    }
}

/// The fixture reads as meant: each switch gives its own chassis serial
/// and the extender's, which both list.
#[test]
fn each_switch_of_the_pair_lists_the_extender_cabled_to_both() {
    for (d, chassis) in pair_with_a_shared_extender()
        .iter()
        .zip(["FAKECHASSA1", "FAKECHASSB1"])
    {
        let serials: Vec<String> = d
            .rows("device")
            .iter()
            .flat_map(|r| r.list("serial"))
            .collect();
        assert!(serials.iter().any(|s| s == chassis), "{serials:?}");
        assert!(serials.iter().any(|s| s == "FAKEFEX0101"), "{serials:?}");
    }
}

/// A fabric extender cabled to both switches of a vPC pair is in the
/// inventory of both. It is a part both list, not what either is: the two
/// chassis serials differ, so they are two devices.
#[test]
fn a_fabric_extender_in_both_inventories_does_not_make_the_pair_one_device() {
    let g = build(&pair_with_a_shared_extender());
    assert_two_switches(
        &g,
        ("core-a", "core-a", CORE_A),
        ("core-b", "core-b", CORE_B),
    );
}

/// What the page is handed: two devices, each at its own management
/// address with its own chassis serial, neither listing the other's
/// address among its own.
#[test]
fn the_page_is_handed_each_switch_at_its_own_address_with_its_own_serial() {
    let g = build(&pair_with_a_shared_extender());
    let view = crawl_view::view(&g);
    let read: Vec<_> = view
        .devices
        .iter()
        .filter(|d| matches!(d.reached_by, corelens_discover::crawl::ReachedBy::Ssh))
        .collect();
    assert_eq!(
        read.iter()
            .map(|d| (d.hostname.as_str(), d.address.as_str(), d.serial.as_deref()))
            .collect::<Vec<_>>(),
        vec![
            ("core-a", CORE_A, Some("FAKECHASSA1")),
            ("core-b", CORE_B, Some("FAKECHASSB1")),
        ]
    );
    for (d, peer) in read.iter().zip([CORE_B, CORE_A]) {
        assert!(
            !d.addresses.iter().any(|a| a.ip == peer),
            "{} lists {peer}: {:?}",
            d.hostname,
            d.addresses
        );
    }
}

/// Two switches joined by a direct-attach cable: each end's transceiver
/// gives the cable's one serial, so `show inventory` on both lists it.
#[test]
fn a_cable_whose_two_ends_give_one_serial_does_not_make_two_switches_one() {
    let switch = |id: &str, host: &str, chassis: &str| {
        device(
            id,
            host,
            "cisco_ios",
            vec![
                (
                    "device",
                    vec![
                        row("show_version", &[("hostname", id), ("serial", chassis)]),
                        row(
                            "show_inventory",
                            &[("model", "C9500-48Y4C"), ("serial", chassis)],
                        ),
                        row(
                            "show_inventory",
                            &[("model", "SFP-H25G-CU1M"), ("serial", "FAKEDAC0001")],
                        ),
                    ],
                ),
                ("ip_address", vec![address("Vlan99", host)]),
            ],
        )
    };
    let g = build(&[
        switch("dist-a", CORE_A, "FAKEDISTA01"),
        switch("dist-b", CORE_B, "FAKEDISTB01"),
    ]);
    assert_two_switches(
        &g,
        ("dist-a", "dist-a", CORE_A),
        ("dist-b", "dist-b", CORE_B),
    );
}

/// A part's serial that sorts before the chassis's is still not the
/// device's serial: the page shows the chassis.
#[test]
fn a_device_s_serial_is_its_chassis_not_the_first_part_in_its_inventory() {
    let g = build(&[device(
        "edge-1",
        CORE_A,
        "cisco_ios",
        vec![(
            "device",
            vec![
                row(
                    "show_version",
                    &[("hostname", "edge-1"), ("serial", "FAKEZZCHAS1")],
                ),
                row(
                    "show_inventory",
                    &[("model", "C9300-48P"), ("serial", "FAKEZZCHAS1")],
                ),
                row(
                    "show_inventory",
                    &[("model", "PWR-C1-715WAC"), ("serial", "FAKEAAPSU01")],
                ),
            ],
        )],
    )]);
    assert_eq!(
        node(&g, "edge-1").serials.iter().collect::<Vec<_>>(),
        vec!["FAKEZZCHAS1"]
    );
    let view = crawl_view::view(&g);
    assert_eq!(view.devices[0].serial.as_deref(), Some("FAKEZZCHAS1"));
}

/// A switch whose `show version` gives no serial (IOS XR's does not) is
/// known by the first item its inventory lists, the chassis, and two such
/// switches that list one part are still two.
#[test]
fn with_no_serial_of_its_own_a_device_is_its_inventory_s_first_item() {
    let router = |id: &str, host: &str, rack: &str| {
        device(
            id,
            host,
            "cisco_iosxr",
            vec![
                (
                    "device",
                    vec![
                        row("show_version", &[("hostname", id)]),
                        row("show_inventory", &[("model", "NCS-5501"), ("serial", rack)]),
                        row(
                            "show_inventory",
                            &[("model", "QSFP-100G-CU1M"), ("serial", "FAKEDAC0002")],
                        ),
                    ],
                ),
                ("ip_address", vec![address("MgmtEth0/RP0/CPU0/0", host)]),
            ],
        )
    };
    let g = build(&[
        router("pe-a", CORE_A, "FAKERACKA01"),
        router("pe-b", CORE_B, "FAKERACKB01"),
    ]);
    assert_two_switches(&g, ("pe-a", "pe-a", CORE_A), ("pe-b", "pe-b", CORE_B));
    assert_eq!(
        node(&g, "pe-a").serials.iter().collect::<Vec<_>>(),
        vec!["FAKERACKA01"]
    );
}

/// One of the pair gave no serial (its `show version` was not read). The
/// pair is configured with one system MAC, which each gives as its base
/// MAC: with two different host names they are still two devices.
#[test]
fn a_system_mac_the_pair_shares_does_not_join_two_host_names() {
    let switch = |id: &str, host: &str, serial: Option<&str>| {
        let mut own = vec![("hostname", id), ("base_mac", "02:01:00:00:01:00")];
        if let Some(s) = serial {
            own.push(("serial", s));
        }
        device(
            id,
            host,
            "aoscx",
            vec![
                ("device", vec![row("show_system", &own)]),
                ("ip_address", vec![address("vlan99", host)]),
            ],
        )
    };
    let g = build(&[
        switch("agg-a", CORE_A, Some("FAKEAGGA001")),
        switch("agg-b", CORE_B, None),
    ]);
    assert_two_switches(&g, ("agg-a", "agg-a", CORE_A), ("agg-b", "agg-b", CORE_B));
}

/// Both switches of a pair hold one gateway address (an anycast gateway,
/// or a virtual address no FHRP table was read for), and a collection that
/// dialled that address reached the first. The second, whose serial was
/// not read, owns that address too and is still not the first.
#[test]
fn an_address_both_hold_does_not_join_two_host_names() {
    const GATEWAY: &str = "10.10.10.1";
    let switch = |id: &str, name: &str, host: &str, serial: Option<&str>| {
        let mut own = vec![("hostname", name)];
        if let Some(s) = serial {
            own.push(("serial", s));
        }
        device(
            id,
            host,
            "cisco_nxos",
            vec![
                ("device", vec![row("show_version", &own)]),
                (
                    "ip_address",
                    vec![
                        address("Vlan10", GATEWAY),
                        address("mgmt0", if name == "leaf-a" { CORE_A } else { CORE_B }),
                    ],
                ),
            ],
        )
    };
    let g = build(&[
        switch("leaf-a", "leaf-a", CORE_A, Some("FAKELEAFA01")),
        switch("leaf-b", "leaf-b", CORE_B, None),
        // The gateway address, answered by the first.
        switch("gateway", "leaf-a", GATEWAY, Some("FAKELEAFA01")),
    ]);
    assert_eq!(
        collected(&g).len(),
        2,
        "{:?}",
        g.nodes
            .iter()
            .map(|n| (&n.name, &n.device_ids))
            .collect::<Vec<_>>()
    );
    let mut first = node(&g, "leaf-a").device_ids.clone();
    first.sort();
    assert_eq!(
        first,
        vec!["gateway".to_string(), "leaf-a".to_string()],
        "one switch reached on two of its addresses is one device"
    );
    assert_eq!(node(&g, "leaf-b").device_ids, vec!["leaf-b".to_string()]);
    assert_eq!(node(&g, "leaf-b").mgmt_ip.as_deref(), Some(CORE_B));
}

/// What must stay as it was: one switch reached on two of its addresses is
/// one device, by its serial and by the address it owns, and a neighbour
/// that names it by a part's serial still finds it.
#[test]
fn one_switch_reached_on_two_addresses_is_still_one_device() {
    let reached = |id: &str, host: &str| {
        device(
            id,
            host,
            "cisco_ios",
            vec![
                (
                    "device",
                    vec![
                        row(
                            "show_version",
                            &[("hostname", "core-1"), ("serial", "FAKECORE001")],
                        ),
                        row(
                            "show_inventory",
                            &[("model", "C9500-48Y4C"), ("serial", "FAKECORE001")],
                        ),
                        row(
                            "show_inventory",
                            &[("model", "C9K-PWR-650WAC-R"), ("serial", "FAKEPSU0001")],
                        ),
                    ],
                ),
                (
                    "ip_address",
                    vec![
                        address("Vlan99", CORE_A),
                        address("Loopback0", "10.255.0.1"),
                    ],
                ),
            ],
        )
    };
    let g = build(&[
        reached("by-vlan", CORE_A),
        reached("by-loopback", "10.255.0.1"),
    ]);
    assert_eq!(collected(&g).len(), 1, "{:?}", g.nodes);
    let mut ids = g.nodes[0].device_ids.clone();
    ids.sort();
    assert_eq!(ids, vec!["by-loopback".to_string(), "by-vlan".to_string()]);
}
