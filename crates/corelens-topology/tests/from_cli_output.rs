//! End to end: two switches' raw `show cdp neighbors detail` and
//! `show etherchannel summary`, in IOS's own format, read by the vendored
//! ntc-templates through the Rust engine, normalised into table rows the way
//! a collection stores them, and built. Invented names, documentation
//! addresses.

use std::collections::BTreeMap;
use std::path::PathBuf;

use corelens_catalog::textfsm::Engine;
use corelens_collect::tables::normalise_all;
use corelens_topology::*;

fn engine() -> Engine {
    Engine::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/templates/ntc"))
}

fn rows(template: &str, command: &str, feeds: &[&str], raw: &str) -> Vec<(String, Row)> {
    let parsed: Vec<serde_json::Value> = engine()
        .parse(template, &[], raw)
        .unwrap()
        .into_iter()
        .map(serde_json::Value::Object)
        .collect();
    assert!(!parsed.is_empty(), "{template} read nothing from its input");
    normalise_all(
        &feeds.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        &parsed,
    )
    .into_iter()
    .map(|mut n| {
        if n.table == "neighbor" {
            n.columns.insert("proto".into(), "cdp".into());
        }
        (
            n.table.clone(),
            Row {
                command: command.into(),
                columns: n.columns,
                extra: n.extra,
                at: None,
            },
        )
    })
    .collect()
}

fn cdp(peer: &str, ip: &str, local: &str, remote: &str) -> String {
    format!(
        "-------------------------\nDevice ID: {peer}.lab.example.net\nEntry address(es): \n  IP address: {ip}\nPlatform: cisco WS-C2960X-24TS-L,  Capabilities: Switch IGMP \nInterface: {local},  Port ID (outgoing port): {remote}\nHoldtime : 150 sec\n\nVersion :\nCisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(4)E7, RELEASE SOFTWARE (fc2)\n\nadvertisement version: 2\nNative VLAN: 1\nDuplex: full\nManagement address(es): \n  IP address: {ip}\n\n"
    )
}

const ETHERCHANNEL: &str = "Flags:  D - down        P - bundled in port-channel
        I - stand-alone s - suspended
        H - Hot-standby (LACP only)
        R - Layer3      S - Layer2
        U - in use      N - not in use, no aggregation
        f - failed to allocate aggregator

        M - not in use, minimum links not met
        m - not in use, port not aggregated due to minimum links not met
        u - unsuitable for bundling
        w - waiting to be aggregated
        d - default port

        A - formed by Auto LAG


Number of channel-groups in use: 1
Number of aggregators:           1

Group  Port-channel  Protocol    Ports
------+-------------+-----------+-----------------------------------------------
1      Po1(SU)         LACP      Gi1/0/23(P) Gi1/0/24(P)
";

fn switch(id: &str, host: &str, name: &str, cdp_text: &str) -> DeviceIn {
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    tables.entry("device".into()).or_default().push(Row {
        command: "show_version".into(),
        columns: [("hostname".to_string(), name.to_string())]
            .into_iter()
            .collect(),
        extra: Default::default(),
        at: None,
    });
    for (t, r) in rows(
        "cisco_ios_show_cdp_neighbors_detail",
        "show_cdp_neighbors_detail",
        &["neighbor"],
        cdp_text,
    )
    .into_iter()
    .chain(rows(
        "cisco_ios_show_etherchannel_summary",
        "show_etherchannel_summary",
        &["lag"],
        ETHERCHANNEL,
    )) {
        tables.entry(t).or_default().push(r);
    }
    DeviceIn {
        device_id: id.into(),
        host: host.into(),
        os: Some("cisco_ios".into()),
        role: Some("switch".into()),
        prompt: format!("{name}#"),
        version_text: String::new(),
        tables,
    }
}

#[test]
fn ios_output_through_the_real_templates_builds_one_cable_and_one_bundle() {
    let a_text = [
        cdp(
            "SW-B",
            "192.0.2.2",
            "GigabitEthernet1/0/1",
            "GigabitEthernet1/0/2",
        ),
        cdp(
            "SW-B",
            "192.0.2.2",
            "GigabitEthernet1/0/23",
            "GigabitEthernet1/0/23",
        ),
        cdp(
            "SW-B",
            "192.0.2.2",
            "GigabitEthernet1/0/24",
            "GigabitEthernet1/0/24",
        ),
    ]
    .concat();
    let b_text = [
        cdp(
            "SW-A",
            "192.0.2.1",
            "GigabitEthernet1/0/2",
            "GigabitEthernet1/0/1",
        ),
        cdp(
            "SW-A",
            "192.0.2.1",
            "GigabitEthernet1/0/23",
            "GigabitEthernet1/0/23",
        ),
        cdp(
            "SW-A",
            "192.0.2.1",
            "GigabitEthernet1/0/24",
            "GigabitEthernet1/0/24",
        ),
    ]
    .concat();
    let devices = vec![
        switch("a", "192.0.2.1", "SW-A", &a_text),
        switch("b", "192.0.2.2", "SW-B", &b_text),
    ];
    assert_eq!(
        devices[0].rows("neighbor").len(),
        3,
        "the CDP template read three neighbours"
    );
    assert_eq!(
        devices[0].rows("neighbor")[0].get("rem_mgmt_ip"),
        Some("192.0.2.2")
    );
    assert_eq!(devices[0].rows("lag")[0].get("name"), Some("Po1"));
    let g = build(&devices);
    assert_eq!(
        g.nodes.len(),
        2,
        "{:?}",
        g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
    assert_eq!(g.links.len(), 2, "one cable and one bundle: {:#?}", g.links);
    let cable = g.links.iter().find(|l| l.bundle.is_none()).unwrap();
    assert!(cable.both_directions && cable.confidence == 1.0);
    let bundle = g.links.iter().find(|l| l.bundle.is_some()).unwrap();
    assert_eq!(bundle.bundle.as_ref().unwrap().members.len(), 2);
    assert!(bundle.both_directions);
    assert!(g.findings.is_empty(), "{:?}", g.findings);
}

/// A reply to one of the IOS catalog's commands, read and stored as a
/// collection does it: the catalog's parser and the tables it feeds.
fn ios_reply(id: &str, raw: &str) -> Vec<(String, Row)> {
    catalog_reply("cisco_ios", id, raw)
}

/// The same for any system's catalog.
fn catalog_reply(os: &str, id: &str, raw: &str) -> Vec<(String, Row)> {
    let catalog = corelens_catalog::load::load_file(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../resources/catalog")
            .join(format!("{os}.yaml")),
    )
    .unwrap();
    let command = catalog.commands.iter().find(|c| c.id == id).unwrap();
    let options = corelens_collect::RunOptions {
        engine: Some(std::sync::Arc::new(engine())),
        ..Default::default()
    };
    let reply = corelens_collect::reply::rows_from_reply(
        &corelens_collect::reply::step_of(command),
        raw,
        &catalog,
        &options,
    );
    assert_eq!(reply.outcome.status, "ok", "{:?}", reply.outcome.error);
    reply
        .rows
        .into_iter()
        .map(|n| {
            (
                n.table.clone(),
                Row {
                    command: id.into(),
                    columns: n.columns,
                    extra: n.extra,
                    at: None,
                },
            )
        })
        .collect()
}

/// A layer-2 switch's management address has its prefix length only in
/// `show interfaces` (`Internet address is 192.0.2.7/24`): the brief table
/// gives the address alone, and a switch that routes nothing has no
/// connected route to say it. Two such switches on one subnet are a
/// layer-3 adjacency, each address listed once.
#[test]
fn an_ios_switch_takes_its_prefix_length_from_show_interfaces() {
    let switch = |id: &str, name: &str, ip: &str, mac: &str| {
        let brief = format!(
            "Interface              IP-Address      OK? Method Status                Protocol\nVlan1                  {ip:<15} YES NVRAM  up                    up      \nGigabitEthernet0/1     unassigned      YES unset  up                    up      \n"
        );
        let interfaces = format!(
            "Vlan1 is up, line protocol is up \n  Hardware is EtherSVI, address is {mac} (bia {mac})\n  Internet address is {ip}/24\n  MTU 1500 bytes, BW 1000000 Kbit/sec, DLY 10 usec, \n     reliability 255/255, txload 1/255, rxload 1/255\n  Encapsulation ARPA, loopback not set\n  Keepalive not supported \n  ARP type: ARPA, ARP Timeout 04:00:00\n  Last input 00:00:00, output 00:00:00, output hang never\n  Last clearing of \"show interface\" counters never\n  Input queue: 0/75/0/0 (size/max/drops/flushes); Total output drops: 0\n  Queueing strategy: fifo\n  Output queue: 0/40 (size/max)\n  5 minute input rate 1000 bits/sec, 2 packets/sec\n  5 minute output rate 0 bits/sec, 0 packets/sec\n     1200 packets input, 96000 bytes, 0 no buffer\n     Received 0 broadcasts (0 IP multicasts)\n     0 runts, 0 giants, 0 throttles \n     0 input errors, 0 CRC, 0 frame, 0 overrun, 0 ignored\n     900 packets output, 72000 bytes, 0 underruns\n     0 output errors, 2 interface resets\n     0 unknown protocol drops\n     0 output buffer failures, 0 output buffers swapped out\nGigabitEthernet0/1 is up, line protocol is up (connected) \n  Hardware is Gigabit Ethernet, address is {mac} (bia {mac})\n  MTU 1500 bytes, BW 1000000 Kbit/sec, DLY 10 usec, \n     reliability 255/255, txload 1/255, rxload 1/255\n  Encapsulation ARPA, loopback not set\n"
        );
        let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        tables.entry("device".into()).or_default().push(Row {
            command: "show_version".into(),
            columns: [("hostname".to_string(), name.to_string())]
                .into_iter()
                .collect(),
            extra: Default::default(),
            at: None,
        });
        for (t, r) in ios_reply("show_ip_interface_brief", &brief)
            .into_iter()
            .chain(ios_reply("show_interfaces", &interfaces))
        {
            tables.entry(t).or_default().push(r);
        }
        DeviceIn {
            device_id: id.into(),
            host: ip.into(),
            os: Some("cisco_ios".into()),
            role: Some("switch".into()),
            prompt: format!("{name}#"),
            version_text: String::new(),
            tables,
        }
    };
    let devices = vec![
        switch("a", "ACC-A", "192.0.2.7", "0200.5e00.0a01"),
        switch("b", "ACC-B", "192.0.2.8", "0200.5e00.0b01"),
    ];
    let g = build(&devices);
    for n in &g.nodes {
        assert_eq!(n.addresses.len(), 1, "{}: {:?}", n.name, n.addresses);
        assert_eq!(
            (n.addresses[0].1.as_deref(), n.addresses[0].2),
            (Some("Vlan1"), Some(24)),
            "{}",
            n.name
        );
    }
    assert_eq!(g.l3.len(), 1, "{:#?}", g.l3);
    assert_eq!(g.l3[0].subnet, "192.0.2.0/24");
}

/// The addresses one device has after answering some of its catalog's
/// commands with the captures vendored beside their templates.
fn addresses_from_captures(os: &str, replies: &[(&str, &str)]) -> Vec<(String, Option<u8>)> {
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    tables.entry("device".into()).or_default().push(Row {
        command: "show_version".into(),
        columns: [("hostname".to_string(), "EDGE-A".to_string())]
            .into_iter()
            .collect(),
        extra: Default::default(),
        at: None,
    });
    for (id, capture) in replies {
        let raw = std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../resources/templates/tests")
                .join(capture),
        )
        .unwrap();
        for (t, r) in catalog_reply(os, id, &raw) {
            tables.entry(t).or_default().push(r);
        }
    }
    let g = build(&[DeviceIn {
        device_id: "a".into(),
        host: "192.0.2.200".into(),
        os: Some(os.into()),
        role: None,
        prompt: "EDGE-A#".into(),
        version_text: String::new(),
        tables,
    }]);
    g.nodes[0]
        .addresses
        .iter()
        .inspect(|(ip, iface, _, _)| assert!(iface.is_some(), "{ip} is on no interface"))
        .map(|(ip, _, plen, _)| (ip.clone(), *plen))
        .collect()
}

/// What a capture itself says its addresses are, read without a template:
/// the word after `marker` on each line that has it, where that word is an
/// address, with the length written after it if one is.
fn addresses_written(capture: &str, marker: &str) -> Vec<(String, Option<u8>)> {
    let raw = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../resources/templates/tests")
            .join(capture),
    )
    .unwrap();
    let found: Vec<(String, Option<u8>)> = raw
        .lines()
        .filter_map(|line| {
            let word = match marker {
                // A table: the second column.
                "" => line.split_whitespace().nth(1)?,
                m => line.split_once(m)?.1.split_whitespace().next()?,
            };
            let (ip, len) = match word.split_once('/') {
                Some((ip, len)) => (ip, Some(len.parse::<u8>().ok()?)),
                None => (word, None),
            };
            let address = ip.parse::<std::net::Ipv4Addr>().ok()?;
            (!address.is_loopback()).then(|| (ip.to_string(), len))
        })
        .collect();
    assert!(!found.is_empty(), "{capture} names no address");
    found
}

/// A template that reads an interface's address gives it to the address
/// table, not to the interface table alone: every IPv4 address a capture
/// names is one of the device's addresses, on an interface, with its
/// length where the reply has one. On IOS XR and, over the command line,
/// on AOS-CX nothing else reads an address at all; an ASA's brief table
/// is what is left when one unknown line makes the template of `show
/// interface` give up its whole reply. An address in the loopback range,
/// the same on every box, is none of them.
#[test]
fn an_address_a_template_reads_reaches_the_address_table() {
    for (os, id, capture, marker) in [
        (
            "cisco_iosxr",
            "show_ipv4_interface_brief",
            "cisco_xr/show_ip_interface_brief/cisco_xr_show_ip_interface_brief.raw",
            "",
        ),
        (
            "cisco_iosxr",
            "show_interfaces",
            "cisco_xr/show_interfaces/cisco_xr_show_interfaces.raw",
            "Internet address is ",
        ),
        (
            "aoscx",
            "show_interface",
            "aruba_aoscx/show_interface/show_interface4.raw",
            "IPv4 address ",
        ),
        (
            "cisco_asa",
            "show_interface_ip_brief",
            "cisco_asa/show_interface_ip_brief/cisco_asa_show_interface_ip_brief.raw",
            "",
        ),
    ] {
        let have = addresses_from_captures(os, &[(id, capture)]);
        for (ip, len) in addresses_written(capture, marker) {
            let known = have.iter().find(|(a, _)| *a == ip);
            assert!(
                known.is_some(),
                "{os} {id}: {ip} is not an address of the device: {have:?}"
            );
            if len.is_some() {
                assert_eq!(known.unwrap().1, len, "{os} {id}: the length of {ip}");
            }
        }
        assert!(
            have.iter().all(|(a, _)| !a.starts_with("127.")),
            "{os} {id}: {have:?}"
        );
    }
}

/// A Catalyst pair in StackWise Virtual is one switch of two members:
/// `show switch` gives each member's role and serial, `show
/// stackwise-virtual` (reconstructed from the configuration guide) the
/// same members' virtual link. The members are two, not four, and the
/// stack is StackWise Virtual whichever command was read first.
#[test]
fn a_stackwise_virtual_pair_is_one_switch_of_two_members() {
    let svl = "Stackwise Virtual Configuration:\n--------------------------------\nStackwise Virtual : Enabled\nDomain Number : 10\n\nSwitch  Stackwise Virtual Link  Ports\n------  ----------------------  ------\n1       1                       TenGigabitEthernet1/0/47\n                                TenGigabitEthernet1/0/48\n2       1                       TenGigabitEthernet2/0/47\n                                TenGigabitEthernet2/0/48\n";
    let svl_rows: Vec<Row> = normalise_all(
        &["ha_pair".to_string()],
        &corelens_collect::readers::read("ios_stackwise_virtual", svl).unwrap(),
    )
    .into_iter()
    .map(|n| Row {
        command: "show_stackwise_virtual".into(),
        columns: n.columns,
        extra: n.extra,
        at: None,
    })
    .collect();
    assert_eq!(svl_rows.len(), 2);
    let member = |id: &str, role: &str, serial: &str| Row {
        command: "show_switch".into(),
        columns: [
            ("member", id),
            ("role", role),
            ("serial", serial),
            ("model", "C9500-48Y4C"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect(),
        extra: Default::default(),
        at: None,
    };
    for svl_first in [true, false] {
        let switch_rows = vec![
            member("1", "active", "FAKESVL0001"),
            member("2", "standby", "FAKESVL0002"),
        ];
        let ha: Vec<Row> = if svl_first {
            svl_rows.iter().cloned().chain(switch_rows).collect()
        } else {
            switch_rows
                .into_iter()
                .chain(svl_rows.iter().cloned())
                .collect()
        };
        let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        tables.insert(
            "device".into(),
            vec![Row {
                command: "show_version".into(),
                columns: [("hostname".to_string(), "CORE-SVL".to_string())]
                    .into_iter()
                    .collect(),
                extra: Default::default(),
                at: None,
            }],
        );
        tables.insert("ha_pair".into(), ha);
        let g = build(&[DeviceIn {
            device_id: "core".into(),
            host: "192.0.2.10".into(),
            os: Some("cisco_ios".into()),
            role: Some("switch".into()),
            prompt: "CORE-SVL#".into(),
            version_text: String::new(),
            tables,
        }]);
        let n = &g.nodes[0];
        assert_eq!(
            n.stack_kind.as_deref(),
            Some("svl"),
            "svl first: {svl_first}"
        );
        assert_eq!(n.members.len(), 2, "{:#?}", n.members);
        assert_eq!(
            (n.members[0].role.as_deref(), n.members[0].serial.as_deref()),
            (Some("active"), Some("FAKESVL0001"))
        );
        assert!(n.serials.contains("FAKESVL0002"));
    }
}

/// A controller with one device row and the rows `replies` gave it.
fn controller(os: &str, role: &str, name: &str, replies: Vec<(String, Row)>) -> DeviceIn {
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    tables.entry("device".into()).or_default().push(Row {
        command: "identity".into(),
        columns: [("hostname".to_string(), name.to_string())]
            .into_iter()
            .collect(),
        extra: Default::default(),
        at: None,
    });
    for (t, r) in replies {
        tables.entry(t).or_default().push(r);
    }
    DeviceIn {
        device_id: "ctl".into(),
        host: "192.0.2.2".into(),
        os: Some(os.into()),
        role: Some(role.into()),
        prompt: format!("{name} #"),
        version_text: String::new(),
        tables,
    }
}

/// An access point that only its controller knows, read from the replies
/// the classic crawl's own readers are tested on and handed over as that
/// crawl hands a wireless controller's over: among what the controller
/// manages, found by the controller, with no port at either end, and no
/// cable drawn to it from anywhere. One whose own LLDP names a switch port
/// is drawn by that cable, port and all, and is listed as managed all the
/// same: the relation holds whether or not a cable is known, and it is
/// never a cable of the controller's.
///
/// A firewall's list of the access points it runs is the reply of the
/// crawl's test site, with the second access point's LLDP block taken out;
/// a wireless controller's table is in the layout the crawl's reader was
/// built from (the vendor's documentation, not a capture), invented names
/// and documentation addresses.
#[test]
fn an_access_point_is_managed_by_its_controller_with_or_without_a_known_cable() {
    use corelens_discover::types::{DeviceClass, Protocol};
    let site = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../corelens-discover/fixtures/fortigate_site/get_wireless_controller_wtp_status.txt",
    ))
    .unwrap();
    // One access point's block of the reply, whatever else the reply lists.
    let block = |name: &str| {
        let from = site
            .find(&format!("WTP: {name} "))
            .unwrap_or_else(|| panic!("{name} is in the site's reply"));
        let len = site[from + 4..]
            .find("\nWTP: ")
            .map(|at| at + 5)
            .unwrap_or(site.len() - from);
        site[from..from + len].to_string()
    };
    let yard = block("LAB-AP-YARD");
    let lldp = yard.find("  LLDP").expect("its LLDP block");
    let after = lldp + yard[lldp..].find("  SNMP").expect("the block's end");
    let site = format!(
        "{}{}{}",
        block("LAB-AP-LOBBY"),
        &yard[..lldp],
        &yard[after..]
    );
    // What the crawl's reader makes of it: two, the second with no uplink.
    let read = corelens_discover::fortios::parse_wtp_status(&site);
    assert_eq!(
        read.iter()
            .map(|ap| (ap.name.as_str(), ap.uplink.is_some()))
            .collect::<Vec<_>>(),
        vec![("LAB-AP-LOBBY", true), ("LAB-AP-YARD", false)]
    );
    let fw = controller(
        "fortios",
        "firewall",
        "LAB-FGT-HQ",
        catalog_reply("fortios", "get_wireless_controller_wtp_status", &site),
    );
    let g = build(&[fw]);
    let id = |name: &str| {
        g.nodes
            .iter()
            .find(|n| n.name == name)
            .unwrap_or_else(|| panic!("no {name}: {:#?}", g.nodes))
            .id
            .clone()
    };
    let (fgt, lobby, yard) = (id("LAB-FGT-HQ"), id("LAB-AP-LOBBY"), id("LAB-AP-YARD"));
    // Both are the firewall's to manage; neither is cabled to it.
    let mut managed: Vec<(&str, &str, &str)> = g
        .managed
        .iter()
        .map(|m| (m.controller.as_str(), m.node.as_str(), m.kind.as_str()))
        .collect();
    managed.sort();
    let mut expected = vec![
        (fgt.as_str(), lobby.as_str(), "controller"),
        (fgt.as_str(), yard.as_str(), "controller"),
    ];
    expected.sort();
    assert_eq!(managed, expected);
    // The one cable is the one an access point's own LLDP names, with the
    // switch's port; nothing is drawn to the access point nobody else knows.
    assert_eq!(g.links.len(), 1, "{:#?}", g.links);
    let cable = &g.links[0];
    assert!(cable.kind.is_cable());
    let ends = [
        (&cable.a.node, &cable.a.port),
        (&cable.b.node, &cable.b.port),
    ];
    assert!(
        ends.iter()
            .any(|(n, p)| **n == lobby && p.as_deref() == Some("eth1")),
        "{cable:#?}"
    );
    assert!(
        ends.iter()
            .any(|(n, p)| **n != lobby && **n != fgt && p.is_some()),
        "{cable:#?}"
    );
    let v = crawl_view::view(&g);
    let firewall = v
        .devices
        .iter()
        .find(|d| d.hostname == "LAB-FGT-HQ")
        .unwrap();
    assert!(firewall.neighbors.is_empty(), "{:#?}", firewall.neighbors);
    let mut listed: Vec<_> = firewall
        .details
        .managed
        .iter()
        .map(|m| {
            (
                m.short_name.as_str(),
                m.discovered_by,
                m.class,
                m.local_interface.as_deref(),
                m.remote_interface.as_deref(),
                m.addresses[0].ip.as_str(),
            )
        })
        .collect();
    listed.sort_by(|a, b| a.0.cmp(b.0));
    let ap = |name: &'static str, ip: &'static str| {
        (
            name,
            Protocol::Controller,
            DeviceClass::AccessPoint,
            None,
            None,
            ip,
        )
    };
    assert_eq!(
        listed,
        vec![
            ap("LAB-AP-LOBBY", "192.0.2.41"),
            ap("LAB-AP-YARD", "192.0.2.43")
        ]
    );
    let listed = v
        .not_visited
        .iter()
        .find(|n| n.short_name == "LAB-AP-YARD")
        .expect("listed among what was not logged in to");
    assert_eq!(listed.discovered_by, Protocol::Controller);

    // A wireless controller's table: the crawl's reader gives each access
    // point as a neighbour found by the controller with no port, which the
    // crawl keeps as managed; the collection's reading builds the same.
    let table = "Number of APs.................................... 2\n\nAP Name             Slots  AP Model              Ethernet MAC       Location          Country  IP Address       Clients   DSE Location\n------------------  -----  --------------------  -----------------  ----------------  -------  ---------------  --------  ------------\nAP-LOBBY            2      AIR-AP2802I-E-K9      02:5e:00:00:0a:01  Lobby             GB       192.0.2.11       3         [0 ,0 ,0 ]\nAP-STAIRS           2      AIR-AP1852I-E-K9      02:5e:00:00:0a:02  Stairs            GB       192.0.2.12       0         [0 ,0 ,0 ]\n";
    let crawled = corelens_discover::wlc::parse_ap_table(table);
    assert_eq!(crawled.len(), 2);
    assert!(crawled.iter().all(|n| {
        n.discovered_by == Protocol::Controller
            && n.local_interface.is_none()
            && n.remote_interface.is_none()
    }));
    let wlc = controller(
        "cisco_wlc_aireos",
        "wlc",
        "LAB-WLC",
        catalog_reply("cisco_wlc_aireos", "show_ap_summary", table),
    );
    let g = build(&[wlc]);
    assert!(g.links.is_empty(), "{:#?}", g.links);
    let v = crawl_view::view(&g);
    let wlc = v.devices.iter().find(|d| d.hostname == "LAB-WLC").unwrap();
    assert!(wlc.neighbors.is_empty(), "{:#?}", wlc.neighbors);
    let handed = |n: &corelens_discover::types::Neighbor| {
        (
            n.short_name.clone(),
            n.addresses.first().map(|a| a.ip.clone()),
            n.class,
            n.discovered_by,
            n.local_interface.clone(),
            n.remote_interface.clone(),
        )
    };
    let mut built: Vec<_> = wlc.details.managed.iter().map(handed).collect();
    built.sort_by(|a, b| a.0.cmp(&b.0));
    let mut by_crawl: Vec<_> = crawled.iter().map(handed).collect();
    by_crawl.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(built, by_crawl);
}

/// A switch with one device row and the rows its catalog's replies gave.
fn switch_of(id: &str, os: &str, name: &str, replies: Vec<(String, Row)>) -> DeviceIn {
    let mut d = controller(os, "switch", name, replies);
    d.device_id = id.into();
    d.host = format!("192.0.2.{}", 10 + id.len());
    d.prompt = format!("{name}#");
    d
}

/// The spanning-tree cables `g` draws, as (node name, port) pairs.
type Cable = ((String, String), (String, String));
fn stp_cables(g: &Graph) -> Vec<Cable> {
    let name = |id: &str| g.node(id).map(|n| n.name.clone()).unwrap_or_default();
    g.links
        .iter()
        .filter(|l| l.kind == LinkKind::Stp)
        .map(|l| {
            let mut ends = [
                (name(&l.a.node), l.a.port.clone().unwrap_or_default()),
                (name(&l.b.node), l.b.port.clone().unwrap_or_default()),
            ];
            ends.sort();
            let [a, b] = ends;
            (a, b)
        })
        .collect()
}

/// Two Arista switches with LLDP off: the access switch's root port hears
/// the distribution switch's bridge on its port 128.3, which is Ethernet3
/// there, so spanning tree draws that cable with both ports. The replies
/// are `show spanning-tree detail` in JSON in the layout of a published
/// cEOS-lab capture (see `tables.rs`), with invented addresses: built
/// from documentation, not met on hardware.
#[test]
fn eos_spanning_tree_detail_names_the_far_port_with_lldp_off() {
    let port = |n: u32, role: &str, dmac: &str, dport: u32| {
        format!(
            r#""Ethernet{n}": {{"priority": 128, "linkType": "p2p", "state": "forwarding", "cost": 2000, "role": "{role}", "portNumber": {n}, "isEdgePort": false,
                "detail": {{"designatedBridgePriority": 4096, "designatedBridgeAddress": "{dmac}", "designatedPortNumber": {dport}, "designatedPortPriority": 128}}, "boundaryType": "none"}}"#
        )
    };
    let reply = |own: &str, ports: &[String]| {
        format!(
            r#"{{"spanningTreeInstances": {{"MST0": {{"bridge": {{"priority": 4096, "macAddress": "{own}", "systemIdExtension": 0}}, "protocol": "mstp",
                "rootBridge": {{"priority": 4096, "macAddress": "02:00:00:00:0d:01", "systemIdExtension": 0}},
                "interfaces": {{{}}}}}}}}}"#,
            ports.join(",")
        )
    };
    let dist = reply(
        "02:00:00:00:0d:01",
        &[
            port(3, "designated", "02:00:00:00:0d:01", 3),
            port(4, "designated", "02:00:00:00:0d:01", 4),
        ],
    );
    let acc = reply(
        "02:00:00:00:0a:01",
        &[
            port(49, "root", "02:00:00:00:0d:01", 3),
            port(10, "designated", "02:00:00:00:0a:01", 10),
        ],
    );
    let g = build(&[
        switch_of(
            "dist",
            "arista_eos",
            "DIST",
            catalog_reply("arista_eos", "show_spanning_tree_detail", &dist),
        ),
        switch_of(
            "acc",
            "arista_eos",
            "ACC",
            catalog_reply("arista_eos", "show_spanning_tree_detail", &acc),
        ),
    ]);
    assert_eq!(
        stp_cables(&g),
        vec![(
            ("ACC".to_string(), "Ethernet49".to_string()),
            ("DIST".to_string(), "Ethernet3".to_string())
        )],
        "{:#?}",
        g.links
    );
}

/// The same with two Junos switches: `show spanning-tree bridge` gives
/// each bridge's own MAC, `show spanning-tree interface` each port's
/// number and the designated bridge and port it hears. The replies follow
/// Juniper's YANG for those RPCs (see `tables.rs`), values invented:
/// built from documentation, not met on hardware.
#[test]
fn junos_spanning_tree_names_the_far_port_with_lldp_off() {
    let bridge = |own: &str| {
        format!(
            "<rpc-reply><stp-bridge><context-id>0</context-id><protocol>RSTP</protocol><cist-bridge-parameters><cist-id>0</cist-id><root-bridge><bridge-priority>4096</bridge-priority><bridge-mac>02:00:00:00:0d:01</bridge-mac></root-bridge><this-bridge><bridge-priority>4096</bridge-priority><bridge-mac>{own}</bridge-mac></this-bridge></cist-bridge-parameters></stp-bridge></rpc-reply>"
        )
    };
    let entry = |name: &str, n: u32, role: &str, dmac: &str, dn: u32| {
        format!(
            "<stp-interface-entry><interface-name>{name}</interface-name><port-number>{n}</port-number><designated-port-number>{dn}</designated-port-number><designated-bridge-mac>{dmac}</designated-bridge-mac><port-cost>20000</port-cost><port-state>FWD</port-state><port-role>{role}</port-role><port-priority>128</port-priority><designated-port-priority>128</designated-port-priority><designated-bridge-priority>4096</designated-bridge-priority></stp-interface-entry>"
        )
    };
    let interfaces = |entries: &[String]| {
        format!(
            "<rpc-reply><stp-interface-information><stp-instance><instance-id>0</instance-id><stp-interfaces>{}</stp-interfaces></stp-instance></stp-interface-information></rpc-reply>",
            entries.concat()
        )
    };
    let replies = |own: &str, entries: &[String]| {
        let mut r = catalog_reply("juniper_junos", "show_spanning_tree_bridge", &bridge(own));
        r.extend(catalog_reply(
            "juniper_junos",
            "show_spanning_tree_interface",
            &interfaces(entries),
        ));
        r
    };
    let dist = replies(
        "02:00:00:00:0d:01",
        &[
            entry("ge-0/0/1", 514, "DESG", "02:00:00:00:0d:01", 514),
            entry("ge-0/0/2", 515, "DESG", "02:00:00:00:0d:01", 515),
        ],
    );
    let acc = replies(
        "02:00:00:00:0a:01",
        &[
            entry("ge-0/0/47.0", 560, "ROOT", "02:00:00:00:0d:01", 514),
            entry("ge-0/0/5", 518, "DESG", "02:00:00:00:0a:01", 518),
        ],
    );
    let g = build(&[
        switch_of("dist", "juniper_junos", "DIST", dist),
        switch_of("acc", "juniper_junos", "ACC", acc),
    ]);
    assert_eq!(
        stp_cables(&g),
        vec![(
            ("ACC".to_string(), "ge-0/0/47".to_string()),
            ("DIST".to_string(), "ge-0/0/1".to_string())
        )],
        "{:#?}",
        g.links
    );
}
