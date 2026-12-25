//! A hop looked up in the forwarding table, beside what the routing table
//! holds for the same destination: which protocol put the route there, and
//! when the two tables are said to disagree. On the simulated campus, read
//! as a collection reads it, and on small networks written out by hand.
//! Invented names and documentation or private addresses only.

mod common;

use std::collections::BTreeMap;

use corelens_path::walk::{Decision, Ending, Request};
use corelens_topology::{DeviceIn, Row};

fn req(from: &str, to: &str) -> Request {
    Request {
        from: from.into(),
        to: to.into(),
        ..Default::default()
    }
}

/// DIST-1's CEF table sends 10.100.0.0/24 to the cores; its routing table
/// says OSPF put the route there, at 110/104. CEF itself names no protocol.
#[test]
fn a_cef_hop_says_which_protocol_the_routing_table_gives_the_prefix() {
    let devices = common::collected(&common::network("campus"));
    let out = corelens_path::trace_run(&devices, &req("DIST-1", "10.100.0.10"));
    assert_eq!(out.forward.paths.len(), 2, "{:#?}", out.forward);
    for p in &out.forward.paths {
        let first = &p.hops[0];
        assert_eq!(first.device, "DIST-1");
        assert_eq!(first.decision, Decision::Lpm);
        let m = first.matched.as_ref().unwrap();
        assert_eq!(m.prefix, "10.100.0.0/24");
        assert_eq!(m.table, "forwarding");
        assert_eq!(m.kind, "ospf", "{m:?}");
        assert_eq!((m.distance, m.metric), (Some(110), Some(104)), "{m:?}");
        assert!(m.command.starts_with("fib:"), "{m:?}");
        assert!(matches!(p.ending, Ending::Delivered { .. }), "{p:#?}");
    }
}

/// On the core, CEF holds a host entry for each neighbour on VLAN 100
/// under the connected /24, out of the same interface. That is how CEF
/// keeps an attached subnet, not the two tables disagreeing.
#[test]
fn a_cef_host_entry_under_its_connected_subnet_is_no_disagreement() {
    let devices = common::collected(&common::network("campus"));
    let out = corelens_path::trace_run(&devices, &req("DIST-1", "10.100.0.10"));
    let said: Vec<&String> = out
        .forward
        .warnings
        .iter()
        .chain(
            out.forward
                .paths
                .iter()
                .flat_map(|p| &p.hops)
                .flat_map(|h| &h.notes),
        )
        .filter(|w| w.contains("but the routing table holds"))
        .collect();
    assert!(said.is_empty(), "{said:#?}");
    // The host entry is what was followed, and it is an attached one.
    let last = out.forward.paths[0].hops.last().unwrap();
    let m = last.matched.as_ref().unwrap();
    assert_eq!(
        (m.prefix.as_str(), m.kind.as_str(), m.table.as_str()),
        ("10.100.0.10/32", "connected", "forwarding")
    );
    assert_eq!(last.out_interface.as_deref(), Some("Vlan100"));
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

fn device(name: &str, host: &str, tables: Vec<(&str, Vec<Row>)>) -> DeviceIn {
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
        role: Some("router".into()),
        prompt: format!("{name}#"),
        version_text: String::new(),
        tables: t,
    }
}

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

/// A forwarding-table row: a next hop and an interface and no protocol, or
/// an attached one.
fn fib(prefix: &str, len: &str, nh: &str, iface: &str) -> Row {
    let mut cols = vec![("prefix", prefix), ("mask", len), ("interface", iface)];
    if nh.is_empty() {
        cols.push(("proto", "connected"));
    } else {
        cols.push(("next_hop", nh));
    }
    row("show_forwarding", &cols)
}

/// R1 with 192.0.2.0/24 attached on Vlan10 and 203.0.113.0/24 behind
/// 198.51.100.2, and the forwarding-table rows it is given.
fn r1(forwarding: Vec<Row>) -> DeviceIn {
    device(
        "R1",
        "198.51.100.1",
        vec![
            (
                "ip_address",
                vec![
                    addr("Vlan10", "192.0.2.1", "24"),
                    addr("Gi0/1", "198.51.100.1", "30"),
                ],
            ),
            (
                "route",
                vec![
                    route("192.0.2.0", "24", "C", "", "Vlan10"),
                    route("198.51.100.0", "30", "C", "", "Gi0/1"),
                    route("203.0.113.0", "24", "S", "198.51.100.2", "Gi0/1"),
                ],
            ),
            ("fib", forwarding),
        ],
    )
}

fn disagreements(devices: &[DeviceIn], to: &str) -> Vec<String> {
    corelens_path::trace_run(devices, &req("R1", to))
        .forward
        .warnings
        .into_iter()
        .filter(|w| w.contains("but the routing table holds"))
        .collect()
}

/// Some systems write the host entry with the host itself as its next hop.
#[test]
fn a_host_entry_whose_next_hop_is_the_host_itself_is_no_disagreement() {
    let devices = [r1(vec![
        fib("192.0.2.0", "24", "", "Vlan10"),
        fib("192.0.2.50", "32", "192.0.2.50", "Vlan10"),
        fib("203.0.113.0", "24", "198.51.100.2", "Gi0/1"),
    ])];
    assert!(disagreements(&devices, "192.0.2.50").is_empty());
}

/// The same next hop under a longer or a shorter prefix sends the packet
/// the same way.
#[test]
fn another_prefix_to_the_same_next_hop_is_no_disagreement() {
    let devices = [r1(vec![
        fib("192.0.2.0", "24", "", "Vlan10"),
        fib("203.0.113.0", "25", "198.51.100.2", "Gi0/1"),
    ])];
    assert!(disagreements(&devices, "203.0.113.5").is_empty());
}

/// A routing table names a BGP route's next hop as the protocol gave it, a
/// loopback some hops away; the forwarding table names the neighbour that
/// next hop resolves to. Both send the packet the same way.
#[test]
fn a_next_hop_the_forwarding_table_has_resolved_is_no_disagreement() {
    let mut r1 = r1(vec![
        fib("192.0.2.0", "24", "", "Vlan10"),
        fib("198.51.100.0", "30", "", "Gi0/1"),
        fib("198.51.100.130", "32", "198.51.100.2", "Gi0/1"),
        fib("203.0.113.0", "24", "198.51.100.2", "Gi0/1"),
    ]);
    let routes = r1.tables.get_mut("route").unwrap();
    routes.retain(|r| r.columns.get("prefix").map(String::as_str) != Some("203.0.113.0"));
    routes.push(route("198.51.100.130", "32", "O", "198.51.100.2", "Gi0/1"));
    routes.push(route("203.0.113.0", "24", "B", "198.51.100.130", ""));
    let devices = [r1];
    assert!(
        disagreements(&devices, "203.0.113.5").is_empty(),
        "{:?}",
        disagreements(&devices, "203.0.113.5")
    );
    // Resolved another way than the forwarding table sends it, it is one.
    let mut other = devices[0].clone();
    let fibs = other.tables.get_mut("fib").unwrap();
    fibs.retain(|r| r.columns.get("prefix").map(String::as_str) != Some("203.0.113.0"));
    fibs.push(fib("203.0.113.0", "24", "198.51.100.6", "Gi0/2"));
    let said = disagreements(&[other], "203.0.113.5");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("203.0.113.0/24 (198.51.100.6)")
            && said[0].contains("203.0.113.0/24 (198.51.100.130)"),
        "{said:?}"
    );
}

/// Another next hop is a disagreement, and so is a host entry that leaves
/// by another interface than its subnet is attached on.
#[test]
fn another_way_out_is_a_disagreement_and_is_said() {
    let devices = [r1(vec![
        fib("192.0.2.0", "24", "", "Vlan10"),
        fib("203.0.113.0", "24", "198.51.100.6", "Gi0/2"),
    ])];
    let said = disagreements(&devices, "203.0.113.5");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with(
            "R1: the forwarding table sends 203.0.113.5 by 203.0.113.0/24 (198.51.100.6)"
        ) && said[0].contains("the routing table holds 203.0.113.0/24 (198.51.100.2)"),
        "{said:?}"
    );

    let devices = [r1(vec![
        fib("192.0.2.0", "24", "", "Vlan10"),
        fib("192.0.2.50", "32", "", "Vlan20"),
    ])];
    let said = disagreements(&devices, "192.0.2.50");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("192.0.2.50/32 (Vlan20)") && said[0].contains("192.0.2.0/24 (Vlan10)"),
        "{said:?}"
    );
}

/// A prefix only the forwarding table holds has no protocol to name, and
/// none is made up for it.
#[test]
fn a_prefix_only_the_forwarding_table_holds_names_no_protocol() {
    let devices = [r1(vec![
        fib("192.0.2.0", "24", "", "Vlan10"),
        fib("198.51.100.0", "30", "", "Gi0/1"),
        fib("203.0.113.0", "25", "198.51.100.2", "Gi0/1"),
    ])];
    let out = corelens_path::trace_run(&devices, &req("R1", "203.0.113.5"));
    let m = out.forward.paths[0].hops[0].matched.clone().unwrap();
    assert_eq!(m.prefix, "203.0.113.0/25");
    assert_eq!((m.kind.as_str(), m.distance), ("", None), "{m:?}");
    // The same prefix in both tables: the routing table's protocol.
    let devices = [r1(vec![
        fib("192.0.2.0", "24", "", "Vlan10"),
        fib("198.51.100.0", "30", "", "Gi0/1"),
        fib("203.0.113.0", "24", "198.51.100.2", "Gi0/1"),
    ])];
    let out = corelens_path::trace_run(&devices, &req("R1", "203.0.113.5"));
    let m = out.forward.paths[0].hops[0].matched.clone().unwrap();
    assert_eq!(
        (m.kind.as_str(), m.protocol.as_str()),
        ("static", "S"),
        "{m:?}"
    );
    assert_eq!(m.table, "forwarding");
}
