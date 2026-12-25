//! What a run saw and did not reach, beyond the neighbours it followed.
//!
//! The collection follows CDP/LLDP neighbours and route next hops, and keeps
//! a reason for every one of those it did not visit. Three more kinds of
//! address are in its tables and are followed by nothing: a routing
//! protocol's neighbour (OSPF, BGP, EIGRP, IS-IS), an ARP or endpoint entry
//! whose MAC was registered by a maker of network equipment, and a routed
//! network inside the private ranges that no subnet of the run covers and
//! where no collected device has an address. Each is a candidate, never a
//! device: a maker of switches makes servers and printers too, and a route
//! says a network exists, not what is on it. Nothing here dials anything;
//! the list is there for a person to add to the next run's seeds.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::model::{DeviceIn, Graph, NodeKind};

/// Why an address is a candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnreachedKind {
    /// A routing protocol's neighbour of a collected device.
    RoutingNeighbor,
    /// In a collected device's ARP table or endpoint list, with a MAC from a
    /// maker of network equipment.
    NetworkVendor,
    /// A routed network no subnet of the run covers.
    UncoveredPrefix,
}

/// One address (or, for a routed network, one prefix) the run saw and did
/// not reach.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Unreached {
    /// An address, or `network/length` for an uncovered prefix.
    pub address: String,
    pub kind: UnreachedKind,
    /// The protocol (`OSPF`, `BGP`) or the MAC's registrant.
    pub detail: String,
    /// The collected device whose table named it.
    pub seen_on: String,
}

/// The candidates of one run. `run_subnets` are the run's subnet limit and
/// its scanned subnets (`192.0.2.0/24`); `known` are addresses the run
/// already accounts for: its seeds, every device it tried, and every
/// neighbour it listed as not visited with a reason.
pub fn unreached(
    devices: &[DeviceIn],
    graph: &Graph,
    run_subnets: &[String],
    known: &BTreeSet<String>,
) -> Vec<Unreached> {
    // What the run accounts for: its seeds and tries, what it listed, and
    // every address a node on the map has, collected or named.
    let mut owned: BTreeSet<IpAddr> = known.iter().filter_map(|a| ip(a)).collect();
    for d in devices {
        owned.extend(ip(&d.host));
        for r in d.rows("ip_address") {
            owned.extend(r.get("ip").and_then(ip));
        }
    }
    for n in &graph.nodes {
        owned.extend(n.mgmt_ip.as_deref().and_then(ip));
        owned.extend(n.addresses.iter().filter_map(|(a, ..)| ip(a)));
    }
    // A gateway's virtual address belongs to the routers that share it.
    for d in devices {
        for r in d.rows("fhrp") {
            owned.extend(r.get("vip").and_then(ip));
        }
    }
    let own_macs: BTreeSet<String> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Collected)
        .flat_map(|n| n.macs.iter().filter_map(|m| crate::ifname::mac(m)))
        .collect();
    // The name a collected device is drawn by.
    let names: BTreeMap<&str, &str> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Collected)
        .flat_map(|n| n.device_ids.iter().map(|d| (d.as_str(), n.name.as_str())))
        .collect();
    let name_of = |d: &DeviceIn| -> String {
        names
            .get(d.device_id.as_str())
            .map(|n| n.to_string())
            .unwrap_or_else(|| d.host.clone())
    };

    let mut out: Vec<Unreached> = Vec::new();
    let mut listed: BTreeSet<IpAddr> = BTreeSet::new();
    let mut take = |addr: IpAddr, kind: UnreachedKind, detail: String, seen_on: String| {
        if followable(addr) && !owned.contains(&addr) && listed.insert(addr) {
            out.push(Unreached {
                address: addr.to_string(),
                kind,
                detail,
                seen_on,
            });
        }
    };

    // Routing neighbours: the address the session runs to, else a
    // neighbour id that is an address.
    for d in devices {
        for r in d.rows("routing_neighbor") {
            let Some(addr) = r
                .get("neighbor_ip")
                .and_then(ip)
                .or_else(|| r.get("neighbor_id").and_then(ip))
            else {
                continue;
            };
            let proto = r
                .get("proto")
                .unwrap_or("routing")
                .trim()
                .to_ascii_uppercase();
            take(addr, UnreachedKind::RoutingNeighbor, proto, name_of(d));
        }
    }
    // ARP and endpoint entries whose MAC a maker of network equipment
    // registered, and which is not a collected device's own.
    for d in devices {
        for r in d.rows("arp").iter().chain(d.rows("endpoint")) {
            let (Some(addr), Some(mac)) = (
                r.get("ip").and_then(ip),
                r.get("mac").and_then(crate::ifname::mac),
            ) else {
                continue;
            };
            // A collected device's own MAC, or a virtual router's (HSRP,
            // VRRP, GLBP), which answers for a shared gateway address.
            if own_macs.contains(&mac) || crate::filters::is_virtual_router_mac(&mac) {
                continue;
            }
            let Some(vendor) = corelens_discover::oui::vendor(&mac).filter(|v| network_vendor(v))
            else {
                continue;
            };
            take(
                addr,
                UnreachedKind::NetworkVendor,
                vendor.to_string(),
                name_of(d),
            );
        }
    }
    out.sort_by_key(|u| (u.kind, ip(&u.address)));

    // Routed networks inside the private ranges that no subnet of the run
    // covers and where nothing the run accounts for has an address. One
    // inside another listed network is the larger one's.
    let subnets: Vec<(IpAddr, u8)> = run_subnets
        .iter()
        .flat_map(|s| s.split(','))
        .filter_map(prefix)
        .collect();
    let node_of: BTreeMap<&str, &crate::model::Node> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Collected)
        .flat_map(|n| n.device_ids.iter().map(move |d| (d.as_str(), n)))
        .collect();
    // Each routed network once, with the first device that routes it:
    // routers of one routing domain share most of their table.
    let mut routed: BTreeMap<(IpAddr, u8), (String, String)> = BTreeMap::new();
    for d in devices {
        let Some(node) = node_of.get(d.device_id.as_str()) else {
            continue;
        };
        for r in &node.routes {
            let Some((net, len)) = prefix(&r.prefix) else {
                continue;
            };
            let host = if net.is_ipv4() { 32 } else { 128 };
            if len < 8 || len >= host || !is_private(net) {
                continue;
            }
            routed
                .entry((first(net, len), len))
                .or_insert_with(|| (r.proto.clone(), name_of(d)));
        }
    }
    let nets: BTreeMap<(IpAddr, u8), (String, String)> = routed
        .into_iter()
        .filter(|((net, len), _)| {
            let covered = subnets
                .iter()
                .any(|s| inside(*net, *s) || inside(s.0, (*net, *len)))
                || owned.range(*net..=last(*net, *len)).next().is_some();
            !covered
        })
        .collect();
    for ((net, len), (proto, seen_on)) in &nets {
        let within_another = (8..*len).any(|l| nets.contains_key(&(first(*net, l), l)));
        if !within_another {
            out.push(Unreached {
                address: format!("{net}/{len}"),
                kind: UnreachedKind::UncoveredPrefix,
                detail: proto.clone(),
                seen_on: seen_on.clone(),
            });
        }
    }
    out
}

/// The makers whose registered MACs are on switches, routers, firewalls
/// and access points, by the registrant's name as the IEEE lists it.
const NETWORK_MAKERS: &[&str] = &[
    "cisco systems",
    "cisco meraki",
    "juniper networks",
    "arista",
    "fortinet",
    "palo alto networks",
    "hewlett packard enterprise",
    "extreme networks",
    "ubiquiti",
    "routerboard",
    "mikrotik",
    "huawei technologies",
    "hangzhou h3c",
    "new h3c",
    "ruckus",
    "commscope",
    "check point",
    "sonicwall",
    "watchguard",
    "brocade",
    "allied telesis",
    "edgecore",
    "accton",
    "cumulus",
    "cambium networks",
    "mist systems",
    "force10",
    "silver peak",
    "riverbed",
    "a10 networks",
    "barracuda networks",
    "sophos",
    "nokia solutions",
];

fn network_vendor(registrant: &str) -> bool {
    let r = registrant.trim().to_ascii_lowercase();
    NETWORK_MAKERS.iter().any(|m| r.starts_with(m))
}

fn ip(text: &str) -> Option<IpAddr> {
    text.trim().parse().ok()
}

/// `192.0.2.0/24`, its network and length.
fn prefix(text: &str) -> Option<(IpAddr, u8)> {
    let (a, l) = text.trim().split_once('/')?;
    let a: IpAddr = a.trim().parse().ok()?;
    let l: u8 = l.trim().parse().ok()?;
    (l <= if a.is_ipv4() { 32 } else { 128 }).then_some((a, l))
}

/// The first address of `net/len`.
fn first(net: IpAddr, len: u8) -> IpAddr {
    match net {
        IpAddr::V4(a) => {
            let mask = u32::MAX.checked_shl(32 - u32::from(len)).unwrap_or(0);
            IpAddr::V4((u32::from(a) & mask).into())
        }
        IpAddr::V6(a) => {
            let mask = u128::MAX.checked_shl(128 - u32::from(len)).unwrap_or(0);
            IpAddr::V6((u128::from(a) & mask).into())
        }
    }
}

/// The last address of `net/len`.
fn last(net: IpAddr, len: u8) -> IpAddr {
    match first(net, len) {
        IpAddr::V4(a) => {
            let host = u32::MAX.checked_shr(u32::from(len)).unwrap_or(0);
            IpAddr::V4((u32::from(a) | host).into())
        }
        IpAddr::V6(a) => {
            let host = u128::MAX.checked_shr(u32::from(len)).unwrap_or(0);
            IpAddr::V6((u128::from(a) | host).into())
        }
    }
}

fn inside(ip: IpAddr, (net, len): (IpAddr, u8)) -> bool {
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(n)) => {
            let mask = if len == 0 {
                0
            } else {
                u32::MAX << (32 - u32::from(len))
            };
            u32::from(a) & mask == u32::from(n) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(n)) => {
            let mask = if len == 0 {
                0
            } else {
                u128::MAX << (128 - u32::from(len))
            };
            u128::from(a) & mask == u128::from(n) & mask
        }
        _ => false,
    }
}

/// RFC 1918, the shared range (100.64/10) and IPv6 unique-local: the
/// estate's own networks, as far as an address can say.
fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || (a.octets()[0] == 100 && (a.octets()[1] & 0xc0) == 64),
        IpAddr::V6(a) => (a.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// An address worth naming: not unspecified, loopback, link-local,
/// multicast or broadcast.
fn followable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            !(a.is_unspecified()
                || a.is_loopback()
                || a.is_link_local()
                || a.is_multicast()
                || a.is_broadcast())
        }
        IpAddr::V6(a) => {
            !(a.is_unspecified()
                || a.is_loopback()
                || a.is_multicast()
                || (a.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Row;

    fn row(command: &str, cols: &[(&str, &str)]) -> Row {
        let mut r = Row {
            command: command.into(),
            ..Default::default()
        };
        for (k, v) in cols {
            r.columns.insert((*k).into(), (*v).into());
        }
        r
    }

    /// A router reached on 192.0.2.1: its own addresses, an OSPF and a BGP
    /// neighbour, an ARP table with a switch that announces nothing, a
    /// printer, itself and a neighbour already listed, and a routing table.
    fn router() -> DeviceIn {
        let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        tables.insert(
            "device".into(),
            vec![row(
                "show_version",
                &[("hostname", "RTR-A"), ("mgmt_ip", "192.0.2.1")],
            )],
        );
        tables.insert(
            "ip_address".into(),
            vec![
                row(
                    "show_ip_interface",
                    &[
                        ("interface", "Gi0/0"),
                        ("ip", "192.0.2.1"),
                        ("prefixlen", "24"),
                    ],
                ),
                row(
                    "show_ip_interface",
                    &[
                        ("interface", "Gi0/1"),
                        ("ip", "10.20.0.1"),
                        ("prefixlen", "24"),
                    ],
                ),
            ],
        );
        tables.insert(
            "routing_neighbor".into(),
            vec![
                // An OSPF neighbour nobody else named.
                row(
                    "show_ip_ospf_neighbor",
                    &[
                        ("proto", "ospf"),
                        ("neighbor_id", "198.51.100.77"),
                        ("neighbor_ip", "192.0.2.7"),
                        ("state", "FULL"),
                    ],
                ),
                // A BGP peer that is the router itself on another address: not a candidate.
                row(
                    "show_bgp_summary",
                    &[
                        ("proto", "bgp"),
                        ("neighbor_ip", "10.20.0.1"),
                        ("state", "Established"),
                    ],
                ),
                // A BGP peer the run already listed as not visited, with its reason.
                row(
                    "show_bgp_summary",
                    &[
                        ("proto", "bgp"),
                        ("neighbor_ip", "198.51.100.9"),
                        ("state", "Established"),
                    ],
                ),
            ],
        );
        tables.insert(
            "arp".into(),
            vec![
                // A switch with LLDP off: a Cisco MAC, seen only here.
                row(
                    "show_ip_arp",
                    &[
                        ("ip", "192.0.2.30"),
                        ("mac", "0000.0c00.0030"),
                        ("interface", "Gi0/0"),
                    ],
                ),
                // A MAC no maker of network equipment registered.
                row(
                    "show_ip_arp",
                    &[
                        ("ip", "192.0.2.31"),
                        ("mac", "0200.0000.0031"),
                        ("interface", "Gi0/0"),
                    ],
                ),
                // The OSPF neighbour again: listed once, as a routing neighbour.
                row(
                    "show_ip_arp",
                    &[
                        ("ip", "192.0.2.7"),
                        ("mac", "0000.0c00.0007"),
                        ("interface", "Gi0/0"),
                    ],
                ),
                // The router's own address.
                row(
                    "show_ip_arp",
                    &[
                        ("ip", "192.0.2.1"),
                        ("mac", "0000.0c00.0001"),
                        ("interface", "Gi0/0"),
                    ],
                ),
            ],
        );
        tables.insert(
            "route".into(),
            vec![
                // Its own connected network: covered by its own address.
                row(
                    "show_ip_route",
                    &[
                        ("proto", "C"),
                        ("prefix", "10.20.0.0"),
                        ("mask", "24"),
                        ("interface", "Gi0/1"),
                    ],
                ),
                // A branch network learned by OSPF: nobody was there.
                row(
                    "show_ip_route",
                    &[
                        ("proto", "O"),
                        ("prefix", "10.40.0.0"),
                        ("mask", "24"),
                        ("next_hop", "192.0.2.7"),
                    ],
                ),
                // A smaller piece of the summary below: only the summary is listed.
                row(
                    "show_ip_route",
                    &[
                        ("proto", "O"),
                        ("prefix", "10.55.1.0"),
                        ("mask", "24"),
                        ("next_hop", "192.0.2.7"),
                    ],
                ),
                row(
                    "show_ip_route",
                    &[
                        ("proto", "O"),
                        ("prefix", "10.55.0.0"),
                        ("mask", "16"),
                        ("next_hop", "192.0.2.7"),
                    ],
                ),
                // Inside a subnet the run was told to stay in or scan: covered.
                row(
                    "show_ip_route",
                    &[
                        ("proto", "O"),
                        ("prefix", "10.60.0.0"),
                        ("mask", "24"),
                        ("next_hop", "192.0.2.7"),
                    ],
                ),
                // The default route, one host, and a public network: never a candidate.
                row(
                    "show_ip_route",
                    &[
                        ("proto", "S"),
                        ("prefix", "0.0.0.0"),
                        ("mask", "0"),
                        ("next_hop", "192.0.2.254"),
                    ],
                ),
                row(
                    "show_ip_route",
                    &[
                        ("proto", "O"),
                        ("prefix", "10.70.0.5"),
                        ("mask", "32"),
                        ("next_hop", "192.0.2.7"),
                    ],
                ),
                row(
                    "show_ip_route",
                    &[
                        ("proto", "B"),
                        ("prefix", "203.0.113.0"),
                        ("mask", "24"),
                        ("next_hop", "198.51.100.9"),
                    ],
                ),
            ],
        );
        DeviceIn {
            device_id: "dev-a".into(),
            host: "192.0.2.1".into(),
            os: Some("cisco_ios".into()),
            role: Some("router".into()),
            prompt: "RTR-A#".into(),
            version_text: String::new(),
            tables,
        }
    }

    fn candidates(run_subnets: &[&str]) -> Vec<Unreached> {
        let devices = vec![router()];
        let graph = crate::build(&devices);
        let known: BTreeSet<String> = ["192.0.2.1", "198.51.100.9"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let subnets: Vec<String> = run_subnets.iter().map(|s| s.to_string()).collect();
        unreached(&devices, &graph, &subnets, &known)
    }

    fn find(list: &[Unreached], address: &str) -> Option<Unreached> {
        list.iter().find(|u| u.address == address).cloned()
    }

    #[test]
    fn a_routing_neighbour_and_an_arp_only_switch_are_candidates() {
        let list = candidates(&["10.60.0.0/22"]);
        let ospf = find(&list, "192.0.2.7").expect("the OSPF neighbour is a candidate");
        assert_eq!(ospf.kind, UnreachedKind::RoutingNeighbor);
        assert_eq!(ospf.detail, "OSPF");
        assert_eq!(ospf.seen_on, "RTR-A");
        assert_eq!(
            list.iter().filter(|u| u.address == "192.0.2.7").count(),
            1,
            "an address named twice is listed once: {list:?}"
        );
        let switch = find(&list, "192.0.2.30").expect("the ARP-only switch is a candidate");
        assert_eq!(switch.kind, UnreachedKind::NetworkVendor);
        assert!(switch.detail.contains("Cisco"), "{switch:?}");
        assert_eq!(switch.seen_on, "RTR-A");
    }

    #[test]
    fn what_the_run_already_owns_or_listed_is_not_a_candidate() {
        let list = candidates(&["10.60.0.0/22"]);
        for owned in ["192.0.2.1", "10.20.0.1", "198.51.100.9", "192.0.2.31"] {
            assert!(
                find(&list, owned).is_none(),
                "{owned} should not be a candidate: {list:?}"
            );
        }
    }

    #[test]
    fn a_routed_network_no_subnet_covers_is_a_candidate() {
        let list = candidates(&["10.60.0.0/22"]);
        let prefixes: Vec<&str> = list
            .iter()
            .filter(|u| u.kind == UnreachedKind::UncoveredPrefix)
            .map(|u| u.address.as_str())
            .collect();
        assert_eq!(prefixes, vec!["10.40.0.0/24", "10.55.0.0/16"], "{list:?}");
        let branch = find(&list, "10.40.0.0/24").unwrap();
        assert_eq!(branch.detail, "O");
        assert_eq!(branch.seen_on, "RTR-A");
        // With no subnet given, the network the scan would have covered is listed too.
        let wider = candidates(&[]);
        assert!(find(&wider, "10.60.0.0/24").is_some(), "{wider:?}");
    }

    /// A gateway's virtual address answers from a virtual router's MAC,
    /// which a maker of network equipment registered: it is the routers'
    /// shared address, never a device of its own to log into.
    #[test]
    fn a_virtual_gateway_address_is_not_a_candidate() {
        let mut router = router();
        router.tables.insert(
            "fhrp".into(),
            vec![row(
                "show_standby_brief",
                &[
                    ("proto", "hsrp"),
                    ("group", "10"),
                    ("interface", "Gi0/0"),
                    ("vip", "192.0.2.254"),
                ],
            )],
        );
        let arp = router.tables.get_mut("arp").unwrap();
        for (ip, mac) in [
            // The router's own group, by its virtual MAC.
            ("192.0.2.254", "0000.0c07.ac0a"),
            // Another pair's group the router only sees, HSRP version 2.
            ("192.0.2.253", "0000.0c9f.f00b"),
        ] {
            arp.push(row(
                "show_ip_arp",
                &[("ip", ip), ("mac", mac), ("interface", "Gi0/0")],
            ));
        }
        let devices = vec![router];
        let graph = crate::build(&devices);
        let list = unreached(&devices, &graph, &[], &BTreeSet::new());
        for vip in ["192.0.2.254", "192.0.2.253"] {
            assert!(
                find(&list, vip).is_none(),
                "{vip} is a gateway's virtual address: {list:?}"
            );
        }
        assert!(
            find(&list, "192.0.2.30").is_some(),
            "a real MAC still is: {list:?}"
        );
    }

    /// An estate of a few hundred routers sharing a routing domain of
    /// thousands of networks is listed in well under a second: the list is
    /// worked out while the database is held.
    #[test]
    fn a_large_routing_domain_is_listed_in_good_time() {
        use crate::model::{Node, NodeRoute};
        let routes: Vec<NodeRoute> = (0..1500u32)
            .map(|i| NodeRoute {
                own_context: false,
                vrf: None,
                prefix: format!("10.{}.{}.0/24", 100 + i / 256, i % 256),
                proto: "O".into(),
                next_hops: vec![],
                interface: None,
                ad: None,
                metric: None,
            })
            .collect();
        let mut devices = Vec::new();
        let mut graph = Graph::default();
        for d in 0..120u32 {
            let id = format!("dev-{d}");
            let own: Vec<Row> = (0..40u32)
                .map(|a| {
                    let ip = format!("172.16.{d}.{a}");
                    row("show_ip_interface", &[("ip", ip.as_str())])
                })
                .collect();
            let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
            tables.insert("ip_address".into(), own);
            devices.push(DeviceIn {
                device_id: id.clone(),
                host: format!("172.16.{d}.0"),
                os: None,
                role: None,
                prompt: String::new(),
                version_text: String::new(),
                tables,
            });
            graph.nodes.push(Node {
                id: id.clone(),
                name: format!("R{d}"),
                kind: NodeKind::Collected,
                os: None,
                role: None,
                model: None,
                version: None,
                serials: BTreeSet::new(),
                macs: BTreeSet::new(),
                addresses: vec![],
                mgmt_ip: None,
                stack_kind: None,
                members: vec![],
                pair: None,
                device_ids: vec![id],
                platform: None,
                capabilities: vec![],
                routes: routes.clone(),
            });
        }
        let known: BTreeSet<String> = (0..6000u32)
            .map(|i| format!("172.20.{}.{}", i / 250, i % 250))
            .collect();
        let started = std::time::Instant::now();
        let list = unreached(&devices, &graph, &[], &known);
        let took = started.elapsed();
        assert_eq!(
            list.iter()
                .filter(|u| u.kind == UnreachedKind::UncoveredPrefix)
                .count(),
            1500
        );
        assert!(took < std::time::Duration::from_secs(2), "took {took:?}");
    }
}
