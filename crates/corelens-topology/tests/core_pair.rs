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

/// One RouterOS router from its replies, each read through its catalog
/// step. The replies are written from MikroTik's documentation of each
/// command's layout, not captured: RouterOS prints no host name in either,
/// so the router is known by the name its prompt shows.
fn routeros(name: &str, host: &str, own: &str, shared: &str) -> DeviceIn {
    let catalog: Catalog =
        corelens_catalog::load::load_file(&repo().join("resources/catalog/mikrotik_routeros.yaml"))
            .unwrap();
    let options = corelens_collect::RunOptions {
        engine: Some(std::sync::Arc::new(corelens_catalog::textfsm::Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..Default::default()
    };
    let resource = [
        "                   uptime: 2w1d3h4m5s",
        "                  version: 6.48.6 (long-term)",
        "               build-time: Dec/03/2021 12:15:49",
        "              free-memory: 30.5MiB",
        "             total-memory: 64.0MiB",
        "                      cpu: MIPS 24Kc V7.4",
        "                cpu-count: 1",
        "            cpu-frequency: 650MHz",
        "                 cpu-load: 3%",
        "           free-hdd-space: 4.5MiB",
        "          total-hdd-space: 16.0MiB",
        "  write-sect-since-reboot: 100",
        "         write-sect-total: 1000",
        "               bad-blocks: 0%",
        "        architecture-name: mipsbe",
        "               board-name: hEX",
        "                 platform: MikroTik",
        "",
    ]
    .join("\n");
    let addresses = format!(
        "Flags: X - disabled, I - invalid, D - dynamic\n #   ADDRESS            NETWORK         INTERFACE\n 0   {own}/24      192.0.2.0       ether1\n 1   {shared}/32       {shared}       vrrp1\n"
    );
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (cmd, reply) in [
        ("/system resource print", resource),
        ("/ip address print", addresses),
    ] {
        let command = catalog
            .commands
            .iter()
            .find(|c| c.cmd == cmd)
            .unwrap_or_else(|| panic!("no RouterOS catalog step sends `{cmd}`"));
        let read = corelens_collect::reply::rows_from_reply(
            &corelens_collect::reply::step_of(command),
            &reply,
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
        device_id: name.into(),
        host: host.into(),
        os: Some("mikrotik_routeros".into()),
        role: Some("router".into()),
        prompt: format!("[admin@{name}] > "),
        version_text: String::new(),
        tables,
    }
}

/// Two routers of a VRRP pair whose tables give no host name and no
/// serial: all that says which box a reading is of is the name in its
/// prompt. The collection was seeded at the virtual address, which both
/// list, and reached the second router at its own. They are two devices.
#[test]
fn two_routers_no_table_names_are_told_apart_by_the_names_their_prompts_show() {
    const VIRTUAL: &str = "192.0.2.1";
    let first = routeros("R1", VIRTUAL, "192.0.2.2", VIRTUAL);
    assert!(
        first
            .rows("device")
            .iter()
            .all(|r| r.get("hostname").is_none() && r.get("serial").is_none()),
        "the fixture is meant to give no host name and no serial: {:?}",
        first.rows("device")
    );
    let g = build(&[first, routeros("R2", "192.0.2.3", "192.0.2.3", VIRTUAL)]);
    assert_eq!(
        collected(&g).len(),
        2,
        "{:?}",
        g.nodes
            .iter()
            .map(|n| (&n.name, &n.device_ids))
            .collect::<Vec<_>>()
    );
    assert_eq!(node(&g, "R1").device_ids, vec!["R1".to_string()]);
    assert_eq!(node(&g, "R2").device_ids, vec!["R2".to_string()]);
    assert!(
        !node(&g, "R1")
            .addresses
            .iter()
            .any(|(ip, _, _, _)| ip == "192.0.2.3"),
        "the first router holds the second's own address: {:?}",
        node(&g, "R1").addresses
    );
    // One router reached at the virtual address and at its own is one.
    let g = build(&[
        routeros("R1", VIRTUAL, "192.0.2.2", VIRTUAL),
        DeviceIn {
            device_id: "R1-again".into(),
            ..routeros("R1", "192.0.2.2", "192.0.2.2", VIRTUAL)
        },
    ]);
    assert_eq!(collected(&g).len(), 1, "{:?}", g.nodes);
}

/// Two leaves whose host-name command was not read share an anycast
/// gateway: one address and one MAC on the same interface of both. Their
/// prompts name them, and they are two devices however the collection
/// reached them.
#[test]
fn two_leaves_whose_host_name_was_not_read_do_not_join_on_a_gateway_they_share() {
    const GATEWAY: &str = "10.10.10.1";
    let leaf = |id: &str, host: &str, own: &str| DeviceIn {
        prompt: format!("{id}# "),
        ..device(
            id,
            host,
            "cisco_nxos",
            vec![
                (
                    "interface",
                    vec![row(
                        "show_interface",
                        &[("name", "Vlan10"), ("mac", "02:00:5e:00:53:10")],
                    )],
                ),
                (
                    "ip_address",
                    vec![address("mgmt0", own), address("Vlan10", GATEWAY)],
                ),
            ],
        )
    };
    for first_dialled_at in [CORE_A, GATEWAY] {
        let g = build(&[
            leaf("leaf-a", first_dialled_at, CORE_A),
            leaf("leaf-b", CORE_B, CORE_B),
        ]);
        assert_eq!(
            collected(&g).len(),
            2,
            "the first dialled at {first_dialled_at}: {:?}",
            g.nodes
                .iter()
                .map(|n| (&n.name, &n.device_ids))
                .collect::<Vec<_>>()
        );
        assert_eq!(node(&g, "leaf-a").device_ids, vec!["leaf-a".to_string()]);
        assert_eq!(node(&g, "leaf-b").device_ids, vec!["leaf-b".to_string()]);
    }
}

/// What must stay as it was: one box dialled on two of its addresses, its
/// host name read on one dial only, is one device where the prompt of the
/// other dial is that name as the box shows it: cut to twenty characters
/// (IOS), followed by its failover role (an ASA), or behind the route
/// processor's location (IOS XR), which names no box.
#[test]
fn one_box_dialled_twice_is_one_whatever_its_prompt_makes_of_its_name() {
    let dialled = |id: &str, host: &str, os: &str, hostname: Option<&str>, prompt: &str| DeviceIn {
        prompt: prompt.into(),
        ..device(
            id,
            host,
            os,
            vec![
                (
                    "device",
                    hostname
                        .map(|h| vec![row("show_version", &[("hostname", h)])])
                        .unwrap_or_default(),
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
    for (os, hostname, prompt) in [
        (
            "cisco_ios",
            "distribution-switch-building-a",
            "distribution-switch-#",
        ),
        ("cisco_asa", "edge-fw", "edge-fw/pri/act# "),
        ("cisco_iosxr", "pe-1", "RP/0/RSP0/CPU0:pe-1#"),
        ("cisco_ios", "core-1", "core-1(config)#"),
    ] {
        let g = build(&[
            dialled("named", CORE_A, os, Some(hostname), prompt),
            dialled("unnamed", "10.255.0.1", os, None, prompt),
        ]);
        assert_eq!(
            collected(&g).len(),
            1,
            "{os} {prompt}: {:?}",
            g.nodes
                .iter()
                .map(|n| (&n.name, &n.device_ids))
                .collect::<Vec<_>>()
        );
    }
    // And two boxes whose prompts show two names are two, one of them
    // named by its own table or neither.
    for first in [Some("core-1"), None] {
        let g = build(&[
            dialled("one", CORE_A, "cisco_ios", first, "core-1#"),
            dialled("other", "10.255.0.1", "cisco_ios", None, "core-2#"),
        ]);
        assert_eq!(collected(&g).len(), 2, "{first:?}: {:?}", g.nodes);
    }
}

/// An inventory row as a collection stores it: the item's name beside
/// the row, the model and serial in it.
fn inventory_item(item: &str, model: &str, serial: &str) -> Row {
    let mut r = row("show_inventory", &[("model", model), ("serial", serial)]);
    r.extra
        .insert("inventory_item".into(), serde_json::json!(item));
    r
}

/// A modular router lists its route processor first and its chassis last
/// (classic IOS XR on an ASR 9000 does), and its `show version` gives no
/// serial. The device is its chassis: a route processor is a card that is
/// replaced, and a run before the swap and one after are one router.
#[test]
fn a_device_s_serial_is_its_chassis_wherever_its_inventory_lists_it() {
    // The vendored capture of an ASR 9006, read through the catalog's steps.
    let catalog: Catalog =
        corelens_catalog::load::load_file(&repo().join("resources/catalog/cisco_iosxr.yaml"))
            .unwrap();
    let options = corelens_collect::RunOptions {
        engine: Some(std::sync::Arc::new(corelens_catalog::textfsm::Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..Default::default()
    };
    let capture = std::fs::read_to_string(repo().join(
        "resources/templates/tests/cisco_xr/admin_show_inventory/cisco_xr_admin_show_inventory.raw",
    ))
    .unwrap();
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (cmd, reply) in [
        ("show inventory", capture),
        (
            "show running-config hostname",
            "hostname pe-1\n".to_string(),
        ),
    ] {
        let command = catalog
            .commands
            .iter()
            .find(|c| c.cmd == cmd)
            .unwrap_or_else(|| panic!("no IOS XR catalog step sends `{cmd}`"));
        let step = corelens_collect::reply::step_of(command);
        let read = corelens_collect::reply::rows_from_reply(&step, &reply, &catalog, &options);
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
    let router = DeviceIn {
        device_id: "pe-1".into(),
        host: CORE_A.into(),
        os: Some("cisco_iosxr".into()),
        role: Some("router".into()),
        prompt: "RP/0/RSP0/CPU0:pe-1#".into(),
        version_text: String::new(),
        tables,
    };
    let listed: Vec<&str> = router
        .rows("device")
        .iter()
        .filter_map(|r| r.get("serial"))
        .collect();
    assert_eq!(
        (listed.first(), listed.last()),
        (Some(&"M9YXCZV9QF"), Some(&"JCY98XR393D")),
        "the capture lists the route processor first and the chassis last"
    );
    let g = build(&[router]);
    let n = node(&g, "pe-1");
    assert_eq!(n.serials.iter().collect::<Vec<_>>(), vec!["JCY98XR393D"]);
    assert_eq!(n.model.as_deref(), Some("ASR-9006"));
    let view = crawl_view::view(&g);
    assert_eq!(view.devices[0].serial.as_deref(), Some("JCY98XR393D"));
    assert_eq!(view.devices[0].platform.as_deref(), Some("ASR-9006"));
}

/// Which row is the chassis is said by the item's name and by nothing
/// else. A power supply and a fan are described as the chassis's (`…
/// Chassis Power Supply`) and are parts; a rack is the chassis of a router
/// that names it so; and an inventory that names no chassis is known by
/// its first item, as before.
#[test]
fn the_chassis_is_the_item_named_so_never_one_described_as_the_chassis_s() {
    let with = |items: Vec<Row>| {
        build(&[device(
            "edge-1",
            CORE_A,
            "cisco_nxos",
            vec![(
                "device",
                std::iter::once(row("show_hostname", &[("hostname", "edge-1")]))
                    .chain(items)
                    .collect(),
            )],
        )])
    };
    let serials =
        |g: &Graph| -> Vec<String> { node(g, "edge-1").serials.iter().cloned().collect() };

    // The power supply listed first, described as the chassis's.
    let g = with(vec![
        inventory_item("\"Power Supply 1\"", "NXA-PAC-500W-PE", "FAKEPSU0001"),
        inventory_item("\"Chassis\"", "N9K-C93180YC-FX", "FAKECHAS001"),
    ]);
    assert_eq!(serials(&g), ["FAKECHAS001"]);
    assert_eq!(node(&g, "edge-1").model.as_deref(), Some("N9K-C93180YC-FX"));

    // A rack is the chassis of a router that calls it one.
    let g = with(vec![
        inventory_item("0/RP0", "NCS-55A1-24H", "FAKERP00001"),
        inventory_item("Rack 0", "NCS-55A1-24H", "FAKERACK001"),
    ]);
    assert_eq!(serials(&g), ["FAKERACK001"]);

    // No item is named the chassis: the first one listed, as before.
    let g = with(vec![
        inventory_item("module 0/RSP0/CPU0", "A9K-RSP440-TR", "FAKERSP0001"),
        inventory_item("module 0/1/CPU0", "A9K-MOD160-TR", "FAKEMOD0001"),
    ]);
    assert_eq!(serials(&g), ["FAKERSP0001"]);

    // An extender's own chassis, listed by the switch it hangs off, is
    // not the switch's, wherever it is listed.
    let g = with(vec![
        inventory_item("FEX 101 CHASSIS", "N2K-C2248TP-E-1GE", "FAKEFEX0101"),
        inventory_item("Chassis", "N9K-C93180YC-FX", "FAKECHAS001"),
    ]);
    assert_eq!(serials(&g), ["FAKECHAS001"]);
}
