//! A first-hop redundancy group whose members are marked down in a what-if:
//! who the protocol would make active next, groups side by side on one
//! interface, a group left with no member, GLBP's several forwarders,
//! IPv6 groups, and the replies each answer rests on. Invented names and
//! documentation addresses only.

use std::collections::BTreeMap;

use corelens_path::walk::{DownLink, Ending, Request, Trace};
use corelens_topology::{DeviceIn, Row};

/// 2026-01-01 00:00:00 UTC.
const AT: i64 = 1_767_225_600_000;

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

fn device(name: &str, host: &str, serial: &str, tables: Vec<(&str, Vec<Row>)>) -> DeviceIn {
    let mut t: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    t.entry("device".into()).or_default().push(row(
        "show_version",
        &[("hostname", name), ("serial", serial)],
    ));
    for (n, rows) in tables {
        t.entry(n.to_string()).or_default().extend(rows);
    }
    DeviceIn {
        device_id: name.to_ascii_lowercase(),
        host: host.into(),
        os: Some("cisco_ios".into()),
        role: Some("l3_switch".into()),
        prompt: format!("{name}#"),
        version_text: String::new(),
        tables: t,
    }
}

fn addr(iface: &str, ip: &str, len: &str) -> Row {
    row(
        "show_ip_interface_brief",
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

/// One FHRP row as a collection keeps it: the CLI command it was read
/// from and when the reply came.
#[derive(Clone)]
struct G {
    proto: &'static str,
    group: &'static str,
    iface: &'static str,
    vip: &'static str,
    state: &'static str,
    prio: Option<&'static str>,
    preempt: Option<&'static str>,
    forwarders: Option<&'static str>,
}

fn g(proto: &'static str, vip: &'static str, state: &'static str, prio: &'static str) -> G {
    G {
        proto,
        group: "30",
        iface: "Vl30",
        vip,
        state,
        prio: Some(prio),
        preempt: None,
        forwarders: None,
    }
}

fn fhrp_row(g: &G) -> Row {
    let cmd = match g.proto {
        "vrrp" => "show vrrp brief",
        "glbp" => "show glbp brief",
        _ => "show standby brief",
    };
    let mut cols = vec![
        ("proto", g.proto),
        ("group", g.group),
        ("interface", g.iface),
        ("vip", g.vip),
        ("state", g.state),
        ("_cmd", cmd),
    ];
    if let Some(p) = g.prio {
        cols.push(("prio", p));
    }
    let mut r = row(&cmd.replace(' ', "_"), &cols);
    r.at = Some(AT);
    if let Some(p) = g.preempt {
        r.extra.insert("preempt".into(), p.into());
    }
    if let Some(f) = g.forwarders {
        r.extra.insert("forwarders".into(), f.into());
    }
    r
}

/// A gateway on the host subnet 192.0.2.128/25 (or 2001:db8:30::/64),
/// with an uplink to R1 on its own /30 and the host's MAC on an edge port.
fn member(name: &str, n: u8, groups: &[G]) -> DeviceIn {
    let ip = format!("192.0.2.{}", 130 + n);
    let ip6 = format!("2001:db8:30::{}", 2 + n);
    let up = format!("198.51.100.{}", 4 * n + 1);
    let up_peer = format!("198.51.100.{}", 4 * n + 2);
    let up_net = format!("198.51.100.{}", 4 * n);
    device(
        name,
        &ip,
        &format!("FAKEGW0000{n}"),
        vec![
            (
                "ip_address",
                vec![
                    addr("Vlan30", &ip, "25"),
                    addr("Vlan30", &ip6, "64"),
                    addr("Gi1/0/1", &up, "30"),
                ],
            ),
            (
                "route",
                vec![
                    route("192.0.2.128", "25", "C", "", "Vlan30"),
                    route("2001:db8:30::", "64", "C", "", "Vlan30"),
                    route(&up_net, "30", "C", "", "Gi1/0/1"),
                    route("0.0.0.0", "0", "S", &up_peer, ""),
                    route("::", "0", "S", &up_peer, ""),
                ],
            ),
            ("fhrp", groups.iter().map(fhrp_row).collect()),
            (
                "arp",
                vec![
                    row(
                        "show_ip_arp",
                        &[
                            ("ip", "192.0.2.140"),
                            ("mac", "0000.0000.1401"),
                            ("interface", "Vlan30"),
                        ],
                    ),
                    row(
                        "show_ipv6_neighbors",
                        &[
                            ("ip", "2001:db8:30::40"),
                            ("mac", "0000.0000.1401"),
                            ("interface", "Vlan30"),
                        ],
                    ),
                ],
            ),
            (
                "mac_table",
                vec![row(
                    "show_mac_address_table",
                    &[
                        ("vlan", "30"),
                        ("mac", "0000.0000.1401"),
                        ("interface", "Gi1/0/12"),
                        ("type", "DYNAMIC"),
                    ],
                )],
            ),
        ],
    )
}

/// R1 faces every member on its own /30 and routes 10.20.0.0/16 by the
/// group's address `via`.
fn r1(members: u8, via: &str) -> DeviceIn {
    let mut addrs = vec![addr("Gi0/9", "192.0.2.250", "25")];
    let mut routes = vec![
        route("192.0.2.128", "25", "C", "", "Gi0/9"),
        route("10.20.0.0", "16", "S", via, ""),
    ];
    for n in 0..members {
        addrs.push(addr(
            &format!("Gi0/{n}"),
            &format!("198.51.100.{}", 4 * n + 2),
            "30",
        ));
        routes.push(route(
            &format!("198.51.100.{}", 4 * n),
            "30",
            "C",
            "",
            &format!("Gi0/{n}"),
        ));
    }
    device(
        "R1",
        "192.0.2.250",
        "FAKER100001",
        vec![("ip_address", addrs), ("route", routes)],
    )
}

fn net(members: &[(&str, Vec<G>)]) -> Vec<DeviceIn> {
    let mut out: Vec<DeviceIn> = members
        .iter()
        .enumerate()
        .map(|(i, (name, gs))| member(name, i as u8, gs))
        .collect();
    out.push(r1(members.len() as u8, "192.0.2.129"));
    out
}

fn trace(devices: &[DeviceIn], from: &str, to: &str, down: &[&str]) -> Trace {
    let req = Request {
        from: from.into(),
        to: to.into(),
        down_devices: down.iter().map(|d| d.to_string()).collect(),
        no_reverse: true,
        ..Default::default()
    };
    corelens_path::trace_run(devices, &req).forward
}

fn starts(t: &Trace) -> Vec<String> {
    t.source.as_ref().unwrap().starts.clone()
}

fn fhrp_warnings(t: &Trace) -> Vec<&String> {
    t.warnings
        .iter()
        .filter(|w| {
            w.contains("FHRP") || w.contains("HSRP") || w.contains("VRRP") || w.contains("GLBP")
        })
        .collect()
}

// ------------------------------------------------------------ who is next

/// HSRP: the standby router takes over from the active one.
#[test]
fn the_hsrp_standby_takes_over_not_every_member() {
    let n = net(&[
        ("GW-A", vec![g("hsrp", "192.0.2.129", "Active", "120")]),
        ("GW-B", vec![g("hsrp", "192.0.2.129", "Listen", "105")]),
        ("GW-C", vec![g("hsrp", "192.0.2.129", "Standby", "110")]),
    ]);
    assert_eq!(
        starts(&trace(&n, "192.0.2.140", "203.0.113.9", &[])),
        ["GW-A"]
    );
    let t = trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A"]);
    assert_eq!(starts(&t), ["GW-C"], "{:?}", t.warnings);
    assert!(
        t.warnings
            .iter()
            .any(|w| w.contains("GW-C is taken to become active") && w.contains("standby")),
        "{:?}",
        t.warnings
    );
}

/// VRRP: the backup with the highest priority becomes master.
#[test]
fn the_vrrp_backup_with_the_highest_priority_becomes_master() {
    let n = net(&[
        ("GW-A", vec![g("vrrp", "192.0.2.129", "Master", "120")]),
        ("GW-B", vec![g("vrrp", "192.0.2.129", "Backup", "100")]),
        ("GW-C", vec![g("vrrp", "192.0.2.129", "Backup", "110")]),
    ]);
    let t = trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A"]);
    assert_eq!(starts(&t), ["GW-C"], "{:?}", t.warnings);
    assert!(
        t.warnings.iter().any(|w| w.contains("priority 110")),
        "{:?}",
        t.warnings
    );
}

/// Equal priorities: the higher interface address wins, as HSRP and VRRP
/// both break the tie.
#[test]
fn equal_priorities_go_to_the_higher_address() {
    let n = net(&[
        ("GW-A", vec![g("vrrp", "192.0.2.129", "Master", "120")]),
        ("GW-B", vec![g("vrrp", "192.0.2.129", "Backup", "100")]),
        ("GW-C", vec![g("vrrp", "192.0.2.129", "Backup", "100")]),
    ]);
    let t = trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A"]);
    // GW-C is 192.0.2.132, GW-B 192.0.2.131.
    assert_eq!(starts(&t), ["GW-C"], "{:?}", t.warnings);
    assert!(
        t.warnings.iter().any(|w| w.contains("192.0.2.132")),
        "{:?}",
        t.warnings
    );
    let n = net(&[
        ("GW-A", vec![g("hsrp", "192.0.2.129", "Active", "120")]),
        ("GW-B", vec![g("hsrp", "192.0.2.129", "Listen", "100")]),
        ("GW-C", vec![g("hsrp", "192.0.2.129", "Listen", "100")]),
    ]);
    assert_eq!(
        starts(&trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A"])),
        ["GW-C"]
    );
}

/// The VRRP address owner runs at 255 and is master while it is up; down,
/// the highest backup takes over.
#[test]
fn the_vrrp_owner_down_leaves_the_highest_backup() {
    let mut owner = g("vrrp", "192.0.2.130", "Master", "255");
    owner.vip = "192.0.2.130";
    let mut n = net(&[
        ("GW-A", vec![owner]),
        ("GW-B", vec![g("vrrp", "192.0.2.130", "Backup", "100")]),
        ("GW-C", vec![g("vrrp", "192.0.2.130", "Backup", "110")]),
    ]);
    n.pop();
    n.push(r1(3, "192.0.2.130"));
    assert_eq!(
        starts(&trace(&n, "192.0.2.140", "203.0.113.9", &[])),
        ["GW-A"]
    );
    assert_eq!(
        starts(&trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A"])),
        ["GW-C"]
    );
    // The owner's own address as a next hop moves with the group.
    let t = trace(&n, "R1", "10.20.1.1", &["GW-A"]);
    assert_eq!(
        t.paths[0].hops[0].next_device.as_deref(),
        Some("GW-C"),
        "{:#?}",
        t.paths
    );
}

/// HSRP preempt: the standby takes over, then a member configured to
/// preempt with a higher priority takes it from the standby. Without
/// preempt it does not.
#[test]
fn a_higher_member_configured_to_preempt_takes_over_from_the_standby() {
    let mut listen = g("hsrp", "192.0.2.129", "Listen", "110");
    listen.preempt = Some("P");
    let n = net(&[
        ("GW-A", vec![g("hsrp", "192.0.2.129", "Active", "120")]),
        ("GW-B", vec![g("hsrp", "192.0.2.129", "Standby", "100")]),
        ("GW-C", vec![listen]),
    ]);
    let t = trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A"]);
    assert_eq!(starts(&t), ["GW-C"], "{:?}", t.warnings);
    assert!(
        t.warnings.iter().any(|w| w.contains("preempt")),
        "{:?}",
        t.warnings
    );
    let n = net(&[
        ("GW-A", vec![g("hsrp", "192.0.2.129", "Active", "120")]),
        ("GW-B", vec![g("hsrp", "192.0.2.129", "Standby", "100")]),
        ("GW-C", vec![g("hsrp", "192.0.2.129", "Listen", "110")]),
    ]);
    assert_eq!(
        starts(&trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A"])),
        ["GW-B"]
    );
}

/// Without every candidate's priority, which one wins is not known: each
/// is followed, and the warning says so.
#[test]
fn without_the_priorities_each_candidate_is_followed_and_said() {
    let mut b = g("vrrp", "192.0.2.129", "Backup", "100");
    b.prio = None;
    let n = net(&[
        ("GW-A", vec![g("vrrp", "192.0.2.129", "Master", "120")]),
        ("GW-B", vec![b]),
        ("GW-C", vec![g("vrrp", "192.0.2.129", "Backup", "110")]),
    ]);
    let t = trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A"]);
    assert_eq!(starts(&t), ["GW-B", "GW-C"]);
    assert!(
        t.warnings.iter().any(|w| w.contains("not known")),
        "{:?}",
        t.warnings
    );
}

// ----------------------------------------------- groups side by side

/// Two groups on one interface, each active on another member: the one
/// whose active router is down moves to the other, and nothing starts at
/// the router that is down.
#[test]
fn of_two_groups_on_one_interface_only_the_one_whose_router_is_down_moves() {
    let two = |s1: &'static str, s2: &'static str| {
        let mut a = g("hsrp", "192.0.2.129", s1, "110");
        a.group = "30";
        let mut b = g("hsrp", "192.0.2.150", s2, "100");
        b.group = "31";
        vec![a, b]
    };
    let n = net(&[
        ("GW-A", two("Active", "Standby")),
        ("GW-B", two("Standby", "Active")),
    ]);
    let base = trace(&n, "192.0.2.140", "203.0.113.9", &[]);
    assert_eq!(starts(&base), ["GW-A", "GW-B"]);
    assert!(fhrp_warnings(&base).is_empty(), "{:?}", base.warnings);
    let t = trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A"]);
    assert_eq!(starts(&t), ["GW-B"], "{:?}", t.warnings);
    assert!(
        t.paths
            .iter()
            .all(|p| !matches!(&p.ending, Ending::Dropped { at, .. } if at == "GW-A")),
        "{:#?}",
        t.paths
    );
    assert!(
        t.warnings
            .iter()
            .any(|w| w.contains("192.0.2.129") && w.contains("GW-B is taken to become active")),
        "{:?}",
        t.warnings
    );
}

// ---------------------------------------------- no member left

/// Every member of the group down: no path, and the warning says no
/// member is left — never a quiet start at a router that is down.
#[test]
fn a_group_with_every_member_down_is_no_path_and_said() {
    let n = net(&[
        ("GW-A", vec![g("hsrp", "192.0.2.129", "Active", "110")]),
        ("GW-B", vec![g("hsrp", "192.0.2.129", "Standby", "100")]),
    ]);
    let t = trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A", "GW-B"]);
    assert!(!t.paths.is_empty());
    assert!(
        t.paths
            .iter()
            .all(|p| matches!(p.ending, Ending::Dropped { .. })),
        "{:#?}",
        t.paths
    );
    assert!(
        t.warnings
            .iter()
            .any(|w| w.contains("no member") && w.contains("192.0.2.129")),
        "{:?}",
        t.warnings
    );
    let how = &t.source.as_ref().unwrap().how;
    assert!(
        how.contains("no member") && !how.contains("is the active FHRP router"),
        "{how}"
    );
}

/// A member the run already showed out of the group (Init: its interface
/// down) cannot take over in the what-if.
#[test]
fn a_member_down_in_the_run_does_not_take_over() {
    let n = net(&[
        ("GW-A", vec![g("hsrp", "192.0.2.129", "Active", "110")]),
        ("GW-B", vec![g("hsrp", "192.0.2.129", "Init", "100")]),
    ]);
    assert_eq!(
        starts(&trace(&n, "192.0.2.140", "203.0.113.9", &[])),
        ["GW-A"]
    );
    let t = trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A"]);
    assert!(
        t.paths
            .iter()
            .all(|p| matches!(p.ending, Ending::Dropped { .. })),
        "{:#?}",
        t.paths
    );
    assert!(
        t.warnings.iter().any(|w| w.contains("no member")),
        "{:?}",
        t.warnings
    );
}

/// The group's interface marked down on the active router takes it out
/// of the group as the router itself would.
#[test]
fn the_active_routers_group_interface_marked_down_moves_the_group() {
    let n = net(&[
        ("GW-A", vec![g("hsrp", "192.0.2.129", "Active", "110")]),
        ("GW-B", vec![g("hsrp", "192.0.2.129", "Standby", "100")]),
    ]);
    let req = Request {
        from: "192.0.2.140".into(),
        to: "203.0.113.9".into(),
        down_links: vec![DownLink {
            device: "GW-A".into(),
            interface: "Vlan30".into(),
        }],
        no_reverse: true,
        ..Default::default()
    };
    let t = corelens_path::trace_run(&n, &req).forward;
    assert_eq!(starts(&t), ["GW-B"], "{:?}", t.warnings);
}

// ---------------------------------------------- down only in the what-if

/// A member down only in the what-if: the trace over the run is as it was,
/// with no FHRP warning; the what-if moves the group, and a route whose
/// next hop is the group's address follows it to the new active router.
#[test]
fn a_member_down_only_in_the_what_if_moves_the_group_and_its_address() {
    let n = net(&[
        ("GW-A", vec![g("hsrp", "192.0.2.129", "Standby", "100")]),
        ("GW-B", vec![g("hsrp", "192.0.2.129", "Active", "110")]),
    ]);
    let base = trace(&n, "R1", "10.20.1.1", &[]);
    assert_eq!(base.paths[0].hops[0].next_device.as_deref(), Some("GW-B"));
    assert!(fhrp_warnings(&base).is_empty(), "{:?}", base.warnings);
    let t = trace(&n, "R1", "10.20.1.1", &["GW-B"]);
    assert_eq!(t.paths.len(), 1, "{:#?}", t.paths);
    assert_eq!(
        t.paths[0].hops[0].next_device.as_deref(),
        Some("GW-A"),
        "{:#?}",
        t.paths
    );
    assert!(
        t.warnings
            .iter()
            .any(|w| w.contains("GW-A is taken to become active")),
        "{:?}",
        t.warnings
    );
}

// ------------------------------------------------------------ GLBP

/// GLBP: every member with an active forwarder forwards for the group,
/// not only the active virtual gateway; with one down, the others take
/// over its forwarder.
#[test]
fn every_glbp_forwarder_forwards_and_the_rest_take_over_one_that_is_down() {
    let mut a = g("glbp", "192.0.2.129", "active", "110");
    a.forwarders = Some("1 active 0007.b400.1e01 local, 2 listen 0007.b400.1e02 192.0.2.131");
    let mut b = g("glbp", "192.0.2.129", "standby", "100");
    b.forwarders = Some("1 listen 0007.b400.1e01 192.0.2.130, 2 active 0007.b400.1e02 local");
    let n = net(&[("GW-A", vec![a]), ("GW-B", vec![b])]);
    let base = trace(&n, "192.0.2.140", "203.0.113.9", &[]);
    assert_eq!(
        starts(&base),
        ["GW-A", "GW-B"],
        "{}",
        base.source.as_ref().unwrap().how
    );
    let t = trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A"]);
    assert_eq!(starts(&t), ["GW-B"], "{:?}", t.warnings);
    assert!(
        t.warnings
            .iter()
            .any(|w| w.contains("GLBP") && w.contains("GW-A")),
        "{:?}",
        t.warnings
    );
}

// ------------------------------------------------------------ IPv6

/// An IPv6 group's address is link-local, outside the host's subnet: the
/// group is the one on the gateway's interface to it.
#[test]
fn an_ipv6_group_on_the_hosts_interface_chooses_its_active_router() {
    let six = |state: &'static str, prio: &'static str| {
        let mut x = g("hsrp", "fe80::5:73ff:fea0:1e", state, prio);
        x.group = "130";
        vec![g("hsrp", "192.0.2.129", "Listen", "100"), x]
    };
    let n = net(&[
        ("GW-A", six("Active", "110")),
        ("GW-B", six("Standby", "100")),
    ]);
    assert_eq!(
        starts(&trace(&n, "2001:db8:30::40", "2001:db8:99::1", &[])),
        ["GW-A"]
    );
    let t = trace(&n, "2001:db8:30::40", "2001:db8:99::1", &["GW-A"]);
    assert_eq!(starts(&t), ["GW-B"], "{:?}", t.warnings);
    // A VRRPv3 group with a global address in the subnet is matched by it.
    let n = net(&[
        ("GW-A", vec![g("vrrp", "2001:db8:30::1", "Backup", "100")]),
        ("GW-B", vec![g("vrrp", "2001:db8:30::1", "Master", "110")]),
    ]);
    assert_eq!(
        starts(&trace(&n, "2001:db8:30::40", "2001:db8:99::1", &[])),
        ["GW-B"]
    );
    assert_eq!(
        starts(&trace(&n, "2001:db8:30::40", "2001:db8:99::1", &["GW-B"])),
        ["GW-A"]
    );
}

// ------------------------------------------------------------ cited

/// The warning names each FHRP row it rests on: the device, the command
/// and when its reply came.
#[test]
fn the_warning_cites_the_rows_it_used() {
    let n = net(&[
        ("GW-A", vec![g("hsrp", "192.0.2.129", "Active", "110")]),
        ("GW-B", vec![g("hsrp", "192.0.2.129", "Standby", "100")]),
    ]);
    let t = trace(&n, "192.0.2.140", "203.0.113.9", &["GW-A"]);
    let w = t
        .warnings
        .iter()
        .find(|w| w.contains("taken to become active"))
        .unwrap_or_else(|| panic!("{:?}", t.warnings));
    for cite in [
        "GW-A `show standby brief` at 2026-01-01 00:00:00 UTC",
        "GW-B `show standby brief` at 2026-01-01 00:00:00 UTC",
    ] {
        assert!(w.contains(cite), "{cite} not in {w}");
    }
    let s = t.source.as_ref().unwrap();
    assert_eq!(
        s.fhrp_read,
        vec![
            ("GW-A".to_string(), "show_standby_brief".to_string()),
            ("GW-B".to_string(), "show_standby_brief".to_string())
        ]
    );
}

/// HSRP for IPv6 derives a group's link-local address from its number, so
/// group 1 on two VLANs shares one address while being two groups. The
/// host's group is the one on the interface facing it, whatever order the
/// rows came in.
#[test]
fn one_ipv6_group_number_on_two_vlans_is_two_groups() {
    let vip = "fe80::5:73ff:fea0:1";
    let on = |iface: &'static str, state: &'static str, prio: &'static str| {
        let mut x = g("hsrp", vip, state, prio);
        x.group = "1";
        x.iface = iface;
        x
    };
    let mut n = net(&[
        (
            "GW-A",
            vec![on("Vl31", "Standby", "100"), on("Vl30", "Active", "110")],
        ),
        (
            "GW-B",
            vec![on("Vl31", "Active", "110"), on("Vl30", "Standby", "100")],
        ),
    ]);
    for (i, d) in n.iter_mut().take(2).enumerate() {
        d.tables.get_mut("ip_address").unwrap().push(addr(
            "Vlan31",
            &format!("2001:db8:31::{}", 2 + i),
            "64",
        ));
        d.tables
            .get_mut("route")
            .unwrap()
            .push(route("2001:db8:31::", "64", "C", "", "Vlan31"));
    }
    let base = trace(&n, "2001:db8:30::40", "2001:db8:99::1", &[]);
    assert_eq!(
        starts(&base),
        ["GW-A"],
        "{}",
        base.source.as_ref().unwrap().how
    );
    let t = trace(&n, "2001:db8:30::40", "2001:db8:99::1", &["GW-A"]);
    assert_eq!(starts(&t), ["GW-B"], "{:?}", t.warnings);
    assert!(
        t.warnings
            .iter()
            .any(|w| w.contains("GW-B is taken to become active") && w.contains("standby")),
        "{:?}",
        t.warnings
    );
}

/// A route whose next hop is the address of a group with every member
/// down has no way left: the walk stops there and says why.
#[test]
fn a_next_hop_whose_group_has_no_member_left_is_no_way() {
    let n = net(&[
        ("GW-A", vec![g("hsrp", "192.0.2.129", "Active", "110")]),
        ("GW-B", vec![g("hsrp", "192.0.2.129", "Standby", "100")]),
    ]);
    let t = trace(&n, "R1", "10.20.1.1", &["GW-A", "GW-B"]);
    assert!(
        !t.paths.is_empty()
            && t.paths
                .iter()
                .all(|p| matches!(&p.ending, Ending::Dropped { at, .. } if at == "R1")),
        "{:#?}",
        t.paths
    );
    assert!(
        t.warnings
            .iter()
            .any(|w| w.contains("no member of the group is left") && w.contains("192.0.2.129")),
        "{:?}",
        t.warnings
    );
}

/// GW-A, the active router, also holds 10.20.1.0/24, where R1's route
/// by the group's address leads.
fn holding_the_destination(mut n: Vec<DeviceIn>) -> Vec<DeviceIn> {
    let a = &mut n[0];
    a.tables
        .get_mut("ip_address")
        .unwrap()
        .push(addr("Gi1/0/2", "10.20.1.254", "24"));
    a.tables
        .get_mut("route")
        .unwrap()
        .push(route("10.20.1.0", "24", "C", "", "Gi1/0/2"));
    n
}

fn trace_links(
    devices: &[DeviceIn],
    from: &str,
    to: &str,
    down: &[&str],
    links: &[(&str, &str)],
) -> Trace {
    let req = Request {
        from: from.into(),
        to: to.into(),
        down_devices: down.iter().map(|d| d.to_string()).collect(),
        down_links: links
            .iter()
            .map(|(d, i)| DownLink {
                device: d.to_string(),
                interface: i.to_string(),
            })
            .collect(),
        no_reverse: true,
        ..Default::default()
    };
    corelens_path::trace_run(devices, &req).forward
}

/// The group's only forwarder with its group interface marked down leaves
/// the group with no member: a route by the group's address is no way,
/// though the device itself is up.
#[test]
fn a_next_hop_whose_only_member_has_its_group_interface_down_is_no_way() {
    let n = holding_the_destination(net(&[(
        "GW-A",
        vec![g("hsrp", "192.0.2.129", "Active", "110")],
    )]));
    let base = trace(&n, "R1", "10.20.1.1", &[]);
    assert!(
        matches!(&base.paths[0].ending, Ending::Delivered { .. }),
        "{:#?}",
        base.paths
    );
    let t = trace_links(&n, "R1", "10.20.1.1", &[], &[("GW-A", "Vlan30")]);
    assert!(
        !t.paths.is_empty()
            && t.paths
                .iter()
                .all(|p| matches!(&p.ending, Ending::Dropped { at, .. } if at == "R1")),
        "{:#?}",
        t.paths
    );
    assert!(
        t.warnings
            .iter()
            .any(|w| w.contains("no member of the group is left") && w.contains("192.0.2.129")),
        "{:?}",
        t.warnings
    );
}

/// The same with the active router's group interface down and the
/// standby router itself down.
#[test]
fn a_next_hop_whose_group_lost_one_member_by_interface_and_one_by_device_is_no_way() {
    let n = holding_the_destination(net(&[
        ("GW-A", vec![g("hsrp", "192.0.2.129", "Active", "110")]),
        ("GW-B", vec![g("hsrp", "192.0.2.129", "Standby", "100")]),
    ]));
    let t = trace_links(&n, "R1", "10.20.1.1", &["GW-B"], &[("GW-A", "Vlan30")]);
    assert!(
        !t.paths.is_empty()
            && t.paths
                .iter()
                .all(|p| matches!(&p.ending, Ending::Dropped { at, .. } if at == "R1")),
        "{:#?}",
        t.paths
    );
    assert!(
        t.warnings
            .iter()
            .any(|w| w.contains("no member of the group is left") && w.contains("192.0.2.129")),
        "{:?}",
        t.warnings
    );
}

/// Puts a device's interface, its address and its attached route, in a VRF.
fn into_vrf(d: &mut DeviceIn, iface: &str, vrf: &str) {
    for t in ["ip_address", "route"] {
        for r in d
            .tables
            .get_mut(t)
            .unwrap()
            .iter_mut()
            .filter(|r| r.columns.get("interface").is_some_and(|i| i == iface))
        {
            r.columns.insert("vrf".into(), vrf.into());
        }
    }
}

/// The same group number and address in another VRF is another tenant's
/// group: a route by the address in the default VRF moves to the default
/// VRF's standby router, never to the other tenant's active one.
#[test]
fn a_next_hop_group_is_read_from_the_members_in_its_own_vrf() {
    let mut n = net(&[
        ("GW-A", vec![g("hsrp", "192.0.2.129", "Active", "110")]),
        ("GW-B", vec![g("hsrp", "192.0.2.129", "Standby", "100")]),
        ("GW-C", vec![g("hsrp", "192.0.2.129", "Active", "120")]),
    ]);
    into_vrf(&mut n[2], "Vlan30", "TENANT-B");
    let base = trace(&n, "R1", "10.20.1.1", &[]);
    assert_eq!(
        base.paths
            .iter()
            .map(|p| p.hops[0].next_device.clone())
            .collect::<Vec<_>>(),
        [Some("GW-A".to_string())],
        "{:#?}",
        base.paths
    );
    let t = trace(&n, "R1", "10.20.1.1", &["GW-A"]);
    assert_eq!(
        t.paths
            .iter()
            .map(|p| p.hops[0].next_device.clone())
            .collect::<Vec<_>>(),
        [Some("GW-B".to_string())],
        "{:#?}",
        t.paths
    );
    assert!(
        t.warnings
            .iter()
            .any(|w| w.contains("GW-B is taken to become active") && !w.contains("GW-C")),
        "{:?}",
        t.warnings
    );
}
