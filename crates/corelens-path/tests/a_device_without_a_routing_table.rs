//! A trace that starts on, or reaches, a device no routing table was
//! collected from. A switch that does not route is a host on the subnet of
//! its address: its own packet goes to the gateway there, where the run
//! names one, and nowhere it is not known to go. On the simulated campus
//! and other simulated networks, read as a collection reads them, and on
//! small networks written out by hand. Invented names and documentation or
//! private addresses only.

mod common;

use std::collections::BTreeMap;
use std::net::IpAddr;

use corelens_path::walk::{Decision, Ending, Path, Request, Trace};
use corelens_path::Net;
use corelens_topology::{DeviceIn, Row};

fn req(from: &str, to: &str) -> Request {
    Request {
        from: from.into(),
        to: to.into(),
        ..Default::default()
    }
}

fn net_of(devices: &[DeviceIn]) -> Net {
    Net::build(devices, &corelens_topology::build(devices))
}

/// Every hop that says the destination is the device's own address is on a
/// device that holds it, and every path that arrives at a device arrives at
/// one that holds what the last hop was looking for.
fn assert_no_false_arrival(net: &Net, trace: &Trace) {
    for p in &trace.paths {
        for h in &p.hops {
            if h.decision == Decision::Local {
                let b = &net.boxes[net.find_box(&h.device).expect("a collected device")];
                let now: Vec<IpAddr> = std::iter::once(h.dst.as_str())
                    .chain(
                        h.nat
                            .iter()
                            .filter(|r| r.field == "destination")
                            .map(|r| r.now.as_str()),
                    )
                    .filter_map(|a| a.parse().ok())
                    .collect();
                assert!(
                    now.iter().any(|a| b.owns(*a)),
                    "{} is said to hold {} and does not: {h:#?}",
                    h.device,
                    h.dst
                );
            }
        }
        if let Ending::Delivered {
            device: Some(d), ..
        } = &p.ending
        {
            let last = p.hops.last().expect("a path that arrives has a hop");
            assert_eq!(&last.device, d, "{p:#?}");
            assert_eq!(last.decision, Decision::Local, "{p:#?}");
        }
    }
}

fn the_path(trace: &Trace) -> &Path {
    assert_eq!(trace.paths.len(), 1, "{trace:#?}");
    &trace.paths[0]
}

// ------------------------------------------------------ the simulated campus

/// ACC-1 is an access switch with `no ip routing`: one address, on VLAN 99,
/// and no routing table. 10.100.0.10 is a server behind the cores.
#[test]
fn a_switch_that_does_not_route_is_never_said_to_hold_the_destination() {
    let devices = common::collected(&common::network("campus"));
    let net = net_of(&devices);
    let acc = &net.boxes[net.find_box("ACC-1").unwrap()];
    assert!(!acc.has_table("route") && !acc.has_table("fib"));
    assert!(!acc.owns("10.100.0.10".parse().unwrap()));

    let out = corelens_path::run(&net, &req("ACC-1", "10.100.0.10"));
    assert!(!out.forward.paths.is_empty());
    for p in &out.forward.paths {
        let first = &p.hops[0];
        assert_eq!(first.device, "ACC-1");
        assert_ne!(first.decision, Decision::Local, "{first:#?}");
        assert!(
            !matches!(&p.ending, Ending::Delivered { device: Some(d), .. } if d == "ACC-1"),
            "{:?}",
            p.ending
        );
    }
    assert_no_false_arrival(&net, &out.forward);
}

/// The switch says which gateway it is set with, in answer to `show ip
/// route 0.0.0.0`, and its packet goes there: nothing is concluded from
/// what else is on its subnet.
#[test]
fn its_packet_goes_to_the_gateway_the_switch_says_it_is_set_with() {
    let devices = common::collected(&common::network("campus"));
    let out = corelens_path::run(&net_of(&devices), &req("ACC-1", "10.100.0.10"));
    let first = &out.forward.paths[0].hops[0];
    assert_eq!(first.decision, Decision::Gateway, "{first:#?}");
    assert_eq!(first.next_hop.as_deref(), Some("10.255.1.254"));
    assert_eq!(first.out_interface.as_deref(), Some("Vlan99"));
    assert!(
        first
            .notes
            .iter()
            .any(|n| n.contains("the default gateway it is set with")
                && n.contains("show ip route default")),
        "{:?}",
        first.notes
    );
}

/// The devices as a run that did not ask for that setting has them.
fn with_no_gateway_stated(mut devices: Vec<DeviceIn>) -> Vec<DeviceIn> {
    for r in devices
        .iter_mut()
        .flat_map(|d| d.tables.values_mut())
        .flatten()
    {
        r.extra.remove("default_gateway");
    }
    devices
}

/// Where nothing states it, the switch's ARP table holds one gateway
/// address on its VLAN 99 interface: the HSRP address the distribution
/// switches share, which DIST-2 is active for. Its packet goes there and on
/// to the servers.
#[test]
fn its_packet_goes_to_the_gateway_its_arp_table_holds_and_on_to_the_destination() {
    let devices = with_no_gateway_stated(common::collected(&common::network("campus")));
    let net = net_of(&devices);
    let out = corelens_path::run(&net, &req("ACC-1", "10.100.0.10"));
    assert!(!out.forward.paths.is_empty(), "{:#?}", out.forward);
    for p in &out.forward.paths {
        let first = &p.hops[0];
        assert_eq!(first.decision, Decision::Gateway, "{first:#?}");
        assert_eq!(first.next_hop.as_deref(), Some("10.255.1.254"));
        assert_eq!(first.out_interface.as_deref(), Some("Vlan99"));
        assert_eq!(first.next_device.as_deref(), Some("DIST-2"));
        assert!(first.matched.is_none());
        // What the choice of gateway rests on is said on the hop.
        assert!(
            first
                .notes
                .iter()
                .any(|n| n.contains("10.255.1.254 is taken to be its gateway")
                    && n.contains("ARP table")),
            "{:?}",
            first.notes
        );
        assert_eq!(p.hops[1].device, "DIST-2");
        assert!(
            matches!(&p.ending, Ending::Delivered { device: None, .. }),
            "{:?}",
            p.ending
        );
        let last = p.hops.last().unwrap();
        assert!(last.device.starts_with("CORE-"), "{last:#?}");
        assert_eq!(last.decision, Decision::Connected);
    }
    // The server is where the campus's answer key has it.
    assert!(
        out.forward.paths.iter().any(|p| matches!(
            &p.ending,
            Ending::Delivered { endpoint: Some(e), .. }
                if e.switch == "CORE-2" && e.port.ends_with("1/0/10")
        )),
        "{:#?}",
        out.forward
            .paths
            .iter()
            .map(|p| &p.ending)
            .collect::<Vec<_>>()
    );
    assert_no_false_arrival(&net, &out.forward);
}

/// From every device of a network to addresses on it and off it: wherever
/// the walk ends, no hop says the packet has arrived on a device that does
/// not hold the address.
#[test]
fn no_trace_over_a_simulated_network_arrives_where_the_address_is_not_held() {
    let mut stopped = 0;
    for name in [
        "campus",
        "office-mixed",
        "multivendor-campus",
        "access-junos",
    ] {
        let devices = common::collected(&common::network(name));
        let net = net_of(&devices);
        // One address of each device, one host each device's ARP table
        // holds, and one address nothing in the network has.
        let mut targets: Vec<String> = vec!["198.51.100.77".into()];
        for b in &net.boxes {
            targets.extend(b.addrs.first().map(|a| a.ip.to_string()));
            targets.extend(
                b.arp
                    .iter()
                    .find(|e| !net.boxes.iter().any(|x| x.owns(e.ip)))
                    .map(|e| e.ip.to_string()),
            );
        }
        targets.sort();
        targets.dedup();
        for b in &net.boxes {
            for to in &targets {
                let trace = corelens_path::trace(
                    &net,
                    &Request {
                        no_reverse: true,
                        ..req(&b.name, to)
                    },
                );
                assert_no_false_arrival(&net, &trace);
                // A hop with no decision is the last of its path, and the
                // path says why it went no further.
                for p in &trace.paths {
                    for (i, h) in p.hops.iter().enumerate() {
                        if h.decision == Decision::Stopped {
                            stopped += 1;
                            assert_eq!(i, p.hops.len() - 1, "{name}: {p:#?}");
                            assert!(
                                !matches!(p.ending, Ending::Delivered { .. }),
                                "{name}: {p:#?}"
                            );
                        }
                    }
                }
            }
        }
    }
    // The check has met what it is about: walks that end with no decision.
    assert!(stopped > 0, "no walk ended without a decision");
}

// ------------------------------------------------- small networks by hand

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

fn device(name: &str, host: &str, role: &str, tables: Vec<(&str, Vec<Row>)>) -> DeviceIn {
    let mut t: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    t.entry("device".into()).or_default().push(row(
        "show_version",
        &[("hostname", name), ("serial", &format!("FAKE{name}"))],
    ));
    for (n, rows) in tables {
        t.entry(n.to_string()).or_default().extend(rows);
    }
    DeviceIn {
        device_id: name.to_ascii_lowercase(),
        host: host.into(),
        os: Some("cisco_ios".into()),
        role: Some(role.into()),
        prompt: format!("{name}#"),
        version_text: String::new(),
        tables: t,
    }
}

/// An address as the brief table gives it: no prefix length.
fn brief(iface: &str, ip: &str) -> Row {
    row(
        "show_ip_interface_brief",
        &[("interface", iface), ("ip", ip)],
    )
}

/// An address as `show interfaces` gives it, with its prefix length.
fn addr(iface: &str, ip: &str, len: &str) -> Row {
    row(
        "show_interfaces",
        &[("interface", iface), ("ip", ip), ("prefixlen", len)],
    )
}

fn route(prefix: &str, len: &str, proto: &str, nh: &str, iface: &str) -> Row {
    let mut cols = vec![("prefix", prefix), ("mask", len), ("proto", proto)];
    if !nh.is_empty() {
        cols.push(("next_hop", nh));
    }
    if !iface.is_empty() {
        cols.push(("interface", iface));
    }
    row("show_ip_route", &cols)
}

fn arp(ip: &str, mac: &str, iface: &str) -> Row {
    row(
        "show_ip_arp",
        &[("ip", ip), ("mac", mac), ("interface", iface)],
    )
}

fn hsrp(iface: &str, vip: &str, state: &str) -> Row {
    row(
        "show_standby_brief",
        &[
            ("proto", "hsrp"),
            ("group", "9"),
            ("interface", iface),
            ("vip", vip),
            ("state", state),
            ("prio", if state == "Active" { "110" } else { "100" }),
        ],
    )
}

/// A router with the management subnet 192.0.2.0/24 on Vlan9 at `ip`, the
/// server subnet 198.51.100.0/24 on Vlan50, and what else it is given.
fn router(name: &str, ip: &str, more: Vec<(&str, Vec<Row>)>) -> DeviceIn {
    let server_side = if name == "R1" {
        "198.51.100.2"
    } else {
        "198.51.100.3"
    };
    let mut tables = vec![
        (
            "ip_address",
            vec![addr("Vlan9", ip, "24"), addr("Vlan50", server_side, "24")],
        ),
        (
            "route",
            vec![
                route("192.0.2.0", "24", "C", "", "Vlan9"),
                route("198.51.100.0", "24", "C", "", "Vlan50"),
            ],
        ),
    ];
    tables.extend(more);
    device(name, ip, "l3_switch", tables)
}

/// A switch that does not route: one address, on Vlan9, given first without
/// its prefix length and then with it, as a Cisco switch's two replies do.
fn switch(more: Vec<(&str, Vec<Row>)>) -> DeviceIn {
    let mut tables = vec![(
        "ip_address",
        vec![
            brief("Vlan9", "192.0.2.21"),
            addr("Vlan9", "192.0.2.21", "24"),
        ],
    )];
    tables.extend(more);
    device("SW1", "192.0.2.21", "access_switch", tables)
}

#[test]
fn the_fhrp_address_on_the_switchs_subnet_is_its_gateway() {
    let devices = [
        switch(vec![]),
        router(
            "R1",
            "192.0.2.2",
            vec![("fhrp", vec![hsrp("Vlan9", "192.0.2.1", "Active")])],
        ),
        router(
            "R2",
            "192.0.2.3",
            vec![("fhrp", vec![hsrp("Vlan9", "192.0.2.1", "Standby")])],
        ),
    ];
    let net = net_of(&devices);
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Gateway);
    assert_eq!(p.hops[0].next_hop.as_deref(), Some("192.0.2.1"));
    assert_eq!(p.hops[0].next_device.as_deref(), Some("R1"));
    assert!(
        p.hops[0]
            .notes
            .iter()
            .any(|n| n.contains("the FHRP address on its subnet 192.0.2.0/24")),
        "{:?}",
        p.hops[0].notes
    );
    assert_eq!(p.hops[1].device, "R1");
    assert_eq!(p.hops[1].decision, Decision::Connected);
    assert!(matches!(p.ending, Ending::Delivered { device: None, .. }));
    assert_no_false_arrival(&net, &out);
}

/// What the switch says it is set with comes before every ground there is
/// to infer a gateway on: the virtual address on its subnet, and the one
/// its ARP table holds.
#[test]
fn a_stated_gateway_outweighs_what_else_the_run_holds() {
    let set_with = |gateway: &str| {
        (
            "device",
            vec![Row {
                command: "show_ip_route_default".into(),
                extra: serde_json::json!({ "default_gateway": gateway })
                    .as_object()
                    .cloned()
                    .unwrap(),
                ..Row::default()
            }],
        )
    };
    let traced = |gateway: &str| {
        let devices = [
            switch(vec![
                set_with(gateway),
                ("arp", vec![arp("192.0.2.1", "0000.0c07.ac09", "Vlan9")]),
            ]),
            router(
                "R1",
                "192.0.2.2",
                vec![("fhrp", vec![hsrp("Vlan9", "192.0.2.1", "Active")])],
            ),
            router("R2", "192.0.2.3", vec![]),
        ];
        corelens_path::trace(&net_of(&devices), &req("SW1", "198.51.100.50"))
    };
    let out = traced("192.0.2.3");
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Gateway);
    assert_eq!(p.hops[0].next_hop.as_deref(), Some("192.0.2.3"));
    assert_eq!(p.hops[0].out_interface.as_deref(), Some("Vlan9"));
    assert_eq!(p.hops[0].next_device.as_deref(), Some("R2"));
    // One it cannot reach is said, and no other is taken in its place.
    let out = traced("203.0.113.9");
    let p = the_path(&out);
    assert!(
        matches!(&p.ending, Ending::Insufficient { reason, .. }
            if reason.contains("203.0.113.9") && reason.contains("on no subnet")),
        "{:?}",
        p.ending
    );
}

#[test]
fn what_is_on_the_switchs_own_subnet_it_reaches_itself() {
    let devices = [
        switch(vec![(
            "arp",
            vec![arp("192.0.2.77", "0200.5e00.0077", "Vlan9")],
        )]),
        router("R1", "192.0.2.2", vec![]),
    ];
    let net = net_of(&devices);
    // A host on the subnet: attached, by the switch's own interface.
    let out = corelens_path::trace(&net, &req("SW1", "192.0.2.77"));
    let p = the_path(&out);
    assert_eq!(p.hops.len(), 1, "{p:#?}");
    assert_eq!(p.hops[0].decision, Decision::Connected);
    assert_eq!(p.hops[0].out_interface.as_deref(), Some("Vlan9"));
    let m = p.hops[0].matched.as_ref().unwrap();
    assert_eq!(
        (m.prefix.as_str(), m.kind.as_str(), m.table.as_str()),
        ("192.0.2.0/24", "connected", "addresses")
    );
    assert!(matches!(p.ending, Ending::Delivered { device: None, .. }));
    // A collected device on the subnet: it arrives there, where the address is held.
    let out = corelens_path::trace(&net, &req("SW1", "192.0.2.2"));
    let p = the_path(&out);
    assert_eq!(
        p.hops.iter().map(|h| h.device.as_str()).collect::<Vec<_>>(),
        ["SW1", "R1"]
    );
    assert_eq!(p.hops[1].decision, Decision::Local);
    assert!(matches!(&p.ending, Ending::Delivered { device: Some(d), .. } if d == "R1"));
    assert_no_false_arrival(&net, &out);
}

#[test]
fn of_two_routers_on_the_subnet_the_one_in_the_switchs_arp_table_is_its_gateway() {
    let with_arp = [
        switch(vec![(
            "arp",
            vec![arp("192.0.2.3", "0200.5e00.0003", "Vlan9")],
        )]),
        router("R1", "192.0.2.2", vec![]),
        router("R2", "192.0.2.3", vec![]),
    ];
    let net = net_of(&with_arp);
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Gateway);
    assert_eq!(p.hops[0].next_hop.as_deref(), Some("192.0.2.3"));
    assert_eq!(p.hops[0].next_device.as_deref(), Some("R2"));
    assert!(
        p.hops[0]
            .notes
            .iter()
            .any(|n| n.contains("R2's address, which SW1's ARP table holds on Vlan9")),
        "{:?}",
        p.hops[0].notes
    );

    // With nothing to choose between them by, the walk says so and stops.
    let without = [
        switch(vec![]),
        router("R1", "192.0.2.2", vec![]),
        router("R2", "192.0.2.3", vec![]),
    ];
    let net = net_of(&without);
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    let p = the_path(&out);
    assert_eq!(p.hops.len(), 1);
    assert_eq!(p.hops[0].decision, Decision::Stopped);
    match &p.ending {
        Ending::Insufficient { at, reason } => {
            assert_eq!(at.as_deref(), Some("SW1"));
            assert!(
                reason.starts_with("No routing table was collected from SW1.")
                    && reason.contains("192.0.2.2 (R1)")
                    && reason.contains("192.0.2.3 (R2)")
                    && reason.contains("which one SW1 uses was not collected"),
                "{reason}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert_no_false_arrival(&net, &out);
}

#[test]
fn a_port_that_is_all_its_vrf_has_is_not_the_subnets_gateway() {
    // R2 has the management subnet on a port in a VRF of its own, with
    // nothing else attached there: a host on the subnet, like the switch.
    let oob = device(
        "R2",
        "192.0.2.3",
        "l3_switch",
        vec![
            (
                "ip_address",
                vec![
                    row(
                        "show_interfaces",
                        &[
                            ("interface", "Gi0/0"),
                            ("ip", "192.0.2.3"),
                            ("prefixlen", "24"),
                            ("vrf", "MGMT"),
                        ],
                    ),
                    addr("Vlan50", "198.51.100.3", "24"),
                ],
            ),
            (
                "route",
                vec![
                    row(
                        "show_ip_route_vrf",
                        &[
                            ("prefix", "192.0.2.0"),
                            ("mask", "24"),
                            ("proto", "C"),
                            ("interface", "Gi0/0"),
                            ("vrf", "MGMT"),
                        ],
                    ),
                    route("198.51.100.0", "24", "C", "", "Vlan50"),
                ],
            ),
        ],
    );
    let devices = [switch(vec![]), router("R1", "192.0.2.2", vec![]), oob];
    let net = net_of(&devices);
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Gateway, "{p:#?}");
    assert_eq!(p.hops[0].next_device.as_deref(), Some("R1"));
    assert!(
        p.hops[0].notes.iter().any(
            |n| n.contains("R1's address, the one collected device that routes for its subnet")
        ),
        "{:?}",
        p.hops[0].notes
    );
}

/// A row of a forwarding table kept for one VRF.
fn fib_in(vrf: &str, prefix: &str, len: &str, iface: &str) -> Row {
    row(
        "show_ip_cef_vrf",
        &[
            ("vrf", vrf),
            ("prefix", prefix),
            ("mask", len),
            ("proto", "connected"),
            ("interface", iface),
        ],
    )
}

/// An interface as its own table gives it: up, or shut down.
fn interface(name: &str, up: bool) -> Row {
    let state = if up { "up" } else { "administratively down" };
    row(
        "show_interfaces",
        &[("name", name), ("admin", state), ("oper", state)],
    )
}

/// A switch that does not route may still hold a table: its management
/// port is in a VRF of its own as it left the factory, and that VRF's
/// forwarding table is collected. It is no table for the packet the switch
/// sends from its address in the global table, which goes to the gateway
/// there as it does from a switch with no table at all.
#[test]
fn a_table_for_another_vrf_is_no_table_for_the_switchs_own_packet() {
    let out_of_band = vec![
        (
            "ip_address",
            vec![row(
                "show_interfaces",
                &[
                    ("interface", "GigabitEthernet0/0"),
                    ("ip", "203.0.113.21"),
                    ("prefixlen", "24"),
                    ("vrf", "Mgmt-vrf"),
                ],
            )],
        ),
        (
            "fib",
            vec![
                fib_in("Mgmt-vrf", "203.0.113.0", "24", "GigabitEthernet0/0"),
                fib_in("Mgmt-vrf", "224.0.0.0", "4", "Null0"),
            ],
        ),
    ];
    let devices = [
        switch(out_of_band.clone()),
        router(
            "R1",
            "192.0.2.2",
            vec![("fhrp", vec![hsrp("Vlan9", "192.0.2.1", "Active")])],
        ),
    ];
    let net = net_of(&devices);
    let sw = &net.boxes[net.find_box("SW1").unwrap()];
    assert!(sw.has_table("fib"), "the switch holds a forwarding table");
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Gateway, "{:?}", p.ending);
    assert_eq!(p.hops[0].next_hop.as_deref(), Some("192.0.2.1"));
    assert_eq!(p.hops[0].out_interface.as_deref(), Some("Vlan9"));
    assert!(
        p.hops[0].notes.iter().any(|n| n.starts_with(
            "No routing table for the global table was collected from SW1, and its own gateway setting is in no table."
        )),
        "{:?}",
        p.hops[0].notes
    );
    assert!(matches!(p.ending, Ending::Delivered { device: None, .. }));
    assert_no_false_arrival(&net, &out);

    // With no gateway in the run it stops, and says which table is missing.
    let alone = [switch(out_of_band.clone())];
    let net = net_of(&alone);
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    match &the_path(&out).ending {
        Ending::Insufficient { reason, .. } => assert!(
            reason.starts_with("No routing table for the global table was collected from SW1")
                && reason.contains("nothing collected names a gateway on its subnet 192.0.2.0/24"),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }

    // Another device's packet routed to it still stops there undecided.
    let routed_to_it = [
        switch(out_of_band),
        router(
            "R1",
            "192.0.2.2",
            vec![(
                "route",
                vec![route("203.0.113.0", "24", "S", "192.0.2.21", "")],
            )],
        ),
    ];
    let net = net_of(&routed_to_it);
    let out = corelens_path::trace(&net, &req("R1", "203.0.113.5"));
    let p = the_path(&out);
    assert_eq!(p.hops.last().unwrap().device, "SW1");
    assert_eq!(p.hops.last().unwrap().decision, Decision::Stopped);
    assert!(
        matches!(&p.ending, Ending::Insufficient { reason, .. } if reason == "No routing table for the global table was collected from SW1."),
        "{:?}",
        p.ending
    );
    assert_no_false_arrival(&net, &out);
}

/// Where the subnet has a virtual gateway address and the switch's own ARP
/// table holds none of it but holds a router's own address there, the
/// router's address is where the switch sends: what its table holds weighs
/// more than what is merely on the subnet. With both in its table, the
/// virtual address is the gateway.
#[test]
fn a_router_the_switch_has_resolved_outweighs_a_virtual_address_it_has_not() {
    let routers = || {
        [
            router(
                "R1",
                "192.0.2.2",
                vec![("fhrp", vec![hsrp("Vlan9", "192.0.2.1", "Standby")])],
            ),
            router(
                "R2",
                "192.0.2.3",
                vec![("fhrp", vec![hsrp("Vlan9", "192.0.2.1", "Active")])],
            ),
        ]
    };
    let [r1, r2] = routers();
    let devices = [
        switch(vec![(
            "arp",
            vec![arp("192.0.2.2", "0200.5e00.0002", "Vlan9")],
        )]),
        r1,
        r2,
    ];
    let net = net_of(&devices);
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Gateway, "{:?}", p.ending);
    assert_eq!(p.hops[0].next_hop.as_deref(), Some("192.0.2.2"));
    assert_eq!(p.hops[0].next_device.as_deref(), Some("R1"));
    assert!(
        p.hops[0]
            .notes
            .iter()
            .any(|n| n.contains("R1's address, which SW1's ARP table holds on Vlan9")),
        "{:?}",
        p.hops[0].notes
    );
    assert_no_false_arrival(&net, &out);

    // Both resolved: the virtual address, as a host is set with it.
    let [r1, r2] = routers();
    let devices = [
        switch(vec![(
            "arp",
            vec![
                arp("192.0.2.2", "0200.5e00.0002", "Vlan9"),
                arp("192.0.2.1", "0000.0c07.ac09", "Vlan9"),
                arp("192.0.2.3", "0200.5e00.0003", "Vlan9"),
            ],
        )]),
        r1,
        r2,
    ];
    let net = net_of(&devices);
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Gateway, "{:?}", p.ending);
    assert_eq!(p.hops[0].next_hop.as_deref(), Some("192.0.2.1"));
    assert!(
        p.hops[0]
            .notes
            .iter()
            .any(|n| n.contains("an FHRP address that SW1's ARP table holds on Vlan9")),
        "{:?}",
        p.hops[0].notes
    );
    assert_eq!(p.hops[0].next_device.as_deref(), Some("R2"));
}

/// An address on an interface the switch itself reports down is on no
/// subnet it can send from: a staging address left on a shut VLAN 1 does
/// not make the switch a device of two subnets. Nor does a loopback's host
/// address, which is a subnet of nothing.
#[test]
fn an_address_on_a_shut_interface_or_a_loopback_is_no_second_subnet() {
    let gateway = || {
        router(
            "R1",
            "192.0.2.2",
            vec![("fhrp", vec![hsrp("Vlan9", "192.0.2.1", "Active")])],
        )
    };
    let shut = [
        switch(vec![
            ("ip_address", vec![addr("Vlan1", "203.0.113.10", "24")]),
            (
                "interface",
                vec![interface("Vlan1", false), interface("Vlan9", true)],
            ),
        ]),
        gateway(),
    ];
    let net = net_of(&shut);
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Gateway, "{:?}", p.ending);
    assert_eq!(p.hops[0].next_hop.as_deref(), Some("192.0.2.1"));
    assert_eq!(p.hops[0].out_interface.as_deref(), Some("Vlan9"));
    // What is on the shut interface's subnet is not attached: it goes to
    // the gateway like anything else that is not on the live subnet.
    let out = corelens_path::trace(&net, &req("SW1", "203.0.113.50"));
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Gateway, "{:?}", p.ending);
    assert_eq!(p.hops[0].out_interface.as_deref(), Some("Vlan9"));

    let looped = [
        switch(vec![(
            "ip_address",
            vec![addr("Loopback0", "203.0.113.200", "32")],
        )]),
        gateway(),
    ];
    let net = net_of(&looped);
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Gateway, "{:?}", p.ending);
    assert_eq!(p.hops[0].next_hop.as_deref(), Some("192.0.2.1"));

    // Two live subnets are still two: which holds the gateway is not known.
    let two = [
        switch(vec![
            ("ip_address", vec![addr("Vlan1", "203.0.113.10", "24")]),
            (
                "interface",
                vec![interface("Vlan1", true), interface("Vlan9", true)],
            ),
        ]),
        gateway(),
    ];
    let net = net_of(&two);
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    match &the_path(&out).ending {
        Ending::Insufficient { reason, .. } => {
            assert!(reason.contains("It has addresses on 2 subnets"), "{reason}")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn with_no_gateway_in_the_run_the_walk_says_so_and_stops() {
    // Nothing collected routes for the switch's subnet.
    let devices = [switch(vec![])];
    let net = net_of(&devices);
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    let p = the_path(&out);
    assert_eq!(p.hops.len(), 1);
    assert_eq!(p.hops[0].decision, Decision::Stopped);
    match &p.ending {
        Ending::Insufficient { reason, .. } => assert!(
            reason.starts_with("No routing table was collected from SW1")
                && reason.contains("nothing collected names a gateway on its subnet 192.0.2.0/24"),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }
    assert_no_false_arrival(&net, &out);
}

#[test]
fn an_address_with_no_prefix_length_leaves_its_subnet_unknown() {
    // Only the brief table: where the subnet ends is not known, so neither
    // is whether the destination is on it.
    let sw = device(
        "SW1",
        "192.0.2.21",
        "access_switch",
        vec![("ip_address", vec![brief("Vlan9", "192.0.2.21")])],
    );
    let devices = [sw, router("R1", "192.0.2.2", vec![])];
    let net = net_of(&devices);
    let out = corelens_path::trace(&net, &req("SW1", "198.51.100.50"));
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Stopped);
    match &p.ending {
        Ending::Insufficient { reason, .. } => assert!(
            reason.contains("no reply gave the prefix length of its address 192.0.2.21"),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_device_with_several_subnets_and_no_table_is_not_taken_for_a_host() {
    // A router whose routing table was not read: what is attached to it is
    // known from its addresses, where it sends the rest is not.
    let r = device(
        "R9",
        "192.0.2.9",
        "router",
        vec![(
            "ip_address",
            vec![
                addr("Gi0/0", "192.0.2.9", "24"),
                addr("Gi0/1", "203.0.113.9", "24"),
            ],
        )],
    );
    let devices = [r, router("R1", "192.0.2.2", vec![])];
    let net = net_of(&devices);
    let out = corelens_path::trace(&net, &req("R9", "198.51.100.50"));
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Stopped);
    match &p.ending {
        Ending::Insufficient { reason, .. } => assert!(
            reason.contains("It has addresses on 2 subnets (192.0.2.0/24, 203.0.113.0/24)"),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }
    let out = corelens_path::trace(&net, &req("R9", "203.0.113.40"));
    let p = the_path(&out);
    assert_eq!(p.hops[0].decision, Decision::Connected);
    assert_eq!(p.hops[0].out_interface.as_deref(), Some("Gi0/1"));
}

#[test]
fn a_packet_routed_to_a_device_with_no_table_stops_there_undecided() {
    // R1 routes 203.0.113.0/24 by the switch's address. Whether the switch
    // forwards another's packet is not known without its table: the walk
    // stops there, and the hop says nothing the ending does not.
    let devices = [
        switch(vec![]),
        router(
            "R1",
            "192.0.2.2",
            vec![(
                "route",
                vec![route("203.0.113.0", "24", "S", "192.0.2.21", "")],
            )],
        ),
    ];
    let net = net_of(&devices);
    let out = corelens_path::trace(&net, &req("R1", "203.0.113.5"));
    let p = the_path(&out);
    assert_eq!(
        p.hops.iter().map(|h| h.device.as_str()).collect::<Vec<_>>(),
        ["R1", "SW1"]
    );
    assert_eq!(p.hops[1].decision, Decision::Stopped);
    assert!(
        matches!(&p.ending, Ending::Insufficient { reason, .. } if reason == "No routing table was collected from SW1."),
        "{:?}",
        p.ending
    );
    assert_no_false_arrival(&net, &out);
}

#[test]
fn a_device_with_no_route_for_the_destination_is_not_said_to_hold_it() {
    let devices = [router("R1", "192.0.2.2", vec![])];
    let net = net_of(&devices);
    let out = corelens_path::trace(&net, &req("R1", "203.0.113.5"));
    let p = the_path(&out);
    assert_eq!(p.hops.len(), 1);
    assert_eq!(p.hops[0].decision, Decision::Stopped);
    assert!(matches!(p.ending, Ending::Dropped { .. }), "{:?}", p.ending);
    assert_no_false_arrival(&net, &out);
}

/// The way back from a switch that does not route starts as its own packet
/// does: by its gateway, not with a claim that it has arrived.
#[test]
fn the_way_back_from_the_switch_goes_by_its_gateway() {
    let devices = [
        switch(vec![]),
        router(
            "R1",
            "192.0.2.2",
            vec![("fhrp", vec![hsrp("Vlan9", "192.0.2.1", "Active")])],
        ),
    ];
    let net = net_of(&devices);
    let out = corelens_path::run(&net, &req("198.51.100.50", "192.0.2.21"));
    let there = the_path(&out.forward);
    assert!(matches!(&there.ending, Ending::Delivered { device: Some(d), .. } if d == "SW1"));
    let back = the_path(out.reverse.as_ref().expect("the way back"));
    assert_eq!(back.hops[0].device, "SW1");
    assert_eq!(back.hops[0].decision, Decision::Gateway);
    assert_eq!(back.hops[0].next_device.as_deref(), Some("R1"));
    assert!(matches!(back.ending, Ending::Delivered { .. }), "{back:#?}");
}

/// The page reads this file in `src/lib/collectedPath.test.ts`, and the
/// browser check of the path's page is answered with it: a switch that
/// does not route hands its packet to its gateway, and the walk ends on
/// the gateway, which has no route for the destination. Rewritten with
/// `UPDATE_PATH_FIXTURE=1`; otherwise a drift fails here.
#[test]
fn the_pages_fixture_of_a_switch_is_what_the_builder_writes() {
    let devices = [
        switch(vec![]),
        router(
            "R1",
            "192.0.2.2",
            vec![("fhrp", vec![hsrp("Vlan9", "192.0.2.1", "Active")])],
        ),
    ];
    let out = corelens_path::run(&net_of(&devices), &req("SW1", "203.0.113.50"));
    let there = the_path(&out.forward);
    assert_eq!(
        there
            .hops
            .iter()
            .map(|h| (h.device.as_str(), h.decision))
            .collect::<Vec<_>>(),
        [("SW1", Decision::Gateway), ("R1", Decision::Stopped)]
    );
    assert!(matches!(there.ending, Ending::Dropped { .. }), "{there:#?}");
    let json = format!("{}\n", serde_json::to_string_pretty(&out).unwrap());
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/path-outcome-switch.json");
    if std::env::var("UPDATE_PATH_FIXTURE").is_ok() {
        std::fs::write(&path, &json).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap_or_default(),
        json,
        "rerun with UPDATE_PATH_FIXTURE=1 and check the page's types"
    );
}
