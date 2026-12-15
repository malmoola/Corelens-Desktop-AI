//! What must not become a link, and the reports that make a bad link
//! visible. A virtual router's MAC is a role, not a box; a management
//! address of 0.0.0.0 or the loopback names nobody; a neighbour named by a
//! MAC is the box with that MAC or nothing. After the graph is built: one
//! end reporting a cable the other end's protocol is silent about, the
//! neighbours nobody collected, and one address or MAC on two boxes.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use crate::identity::Identities;
use crate::ifname::{mac, parse, Class, Dialect};
use crate::model::*;

/// HSRP v1 and v2, VRRP for IPv4 and IPv6, and GLBP's virtual MACs, as
/// their RFCs and Cisco's guides give them (GLBP's `0007.b400.xxyy` from
/// Cisco's configuration guide, not seen on a device here). A frame from
/// one is from whichever router is active, so it identifies none.
pub fn is_virtual_router_mac(m: &str) -> bool {
    let Some(m) = mac(m) else { return false };
    [
        "00000c07ac",
        "00000c9ff",
        "00005e0001",
        "00005e0002",
        "0007b400",
    ]
    .iter()
    .any(|p| m.starts_with(p))
}

/// A cluster's virtual MAC, shared by its members by design: FortiGate
/// FGCP (`00:09:0f:09`), PAN-OS HA (`00:1b:17:00`), SRX chassis cluster
/// (`00:10:db:ff`), each from its vendor's HA guide.
pub fn is_cluster_mac(m: &str) -> bool {
    let Some(m) = mac(m) else { return false };
    ["00090f09", "001b1700", "0010dbff"]
        .iter()
        .any(|p| m.starts_with(p))
}

/// A management address that can name a box: not 0.0.0.0, not the
/// loopback, not link-local, not multicast or broadcast.
pub fn usable_address(ip: &str) -> Option<String> {
    let t = ip.trim();
    let a: IpAddr = t.parse().ok()?;
    let bad = match a {
        IpAddr::V4(v) => {
            v.is_unspecified()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_multicast()
                || v.is_broadcast()
        }
        IpAddr::V6(v) => {
            v.is_unspecified()
                || v.is_loopback()
                || v.is_multicast()
                || (v.segments()[0] & 0xffc0) == 0xfe80
        }
    };
    (!bad).then(|| t.to_string())
}

/// Each collected node's naming rules, from the OS its device was collected as.
pub fn dialects(devices: &[&DeviceIn], ids: &Identities) -> BTreeMap<String, Dialect> {
    let mut out = BTreeMap::new();
    for d in devices {
        if let Some(n) = ids.of_device.get(&d.device_id) {
            out.entry(n.clone())
                .or_insert_with(|| Dialect::of(d.os.as_deref()));
        }
    }
    out
}

fn name_of(graph: &Graph, id: &str) -> String {
    graph
        .node(id)
        .map(|n| n.name.clone())
        .unwrap_or_else(|| id.to_string())
}

/// A cable one end reports by CDP or LLDP while the other end, collected
/// and running the same protocol, says nothing of it: unidirectional, as
/// a port that receives but does not send, or a filtered direction, leaves it.
pub fn unidirectional(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    let mut speaks: BTreeMap<String, BTreeSet<LinkKind>> = BTreeMap::new();
    for d in devices {
        let Some(n) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        for r in d.rows("neighbor") {
            let k = match r.get("proto").unwrap_or("lldp") {
                "cdp" => LinkKind::Cdp,
                "lldp" => LinkKind::Lldp,
                _ => continue,
            };
            speaks.entry(n.clone()).or_default().insert(k);
        }
    }
    let mut found = Vec::new();
    for l in graph
        .links
        .iter()
        .filter(|l| !l.both_directions && matches!(l.kind, LinkKind::Cdp | LinkKind::Lldp))
    {
        let collected = |id: &str| {
            graph
                .node(id)
                .is_some_and(|n| n.kind == NodeKind::Collected)
        };
        if !collected(&l.a.node) || !collected(&l.b.node) {
            continue;
        }
        let spoke: BTreeSet<&String> = l
            .evidence
            .iter()
            .filter_map(|e| ids.of_device.get(&e.device))
            .collect();
        for (near, far) in [(&l.a, &l.b), (&l.b, &l.a)] {
            if spoke.contains(&near.node)
                && !spoke.contains(&far.node)
                && speaks.get(&far.node).is_some_and(|k| k.contains(&l.kind))
            {
                found.push(Finding {
                    kind: "unidirectional_link".into(),
                    note: format!(
                        "{} {} hears {} on {} by {}, but {} does not hear it back though it runs {} elsewhere",
                        name_of(graph, &near.node),
                        near.port.as_deref().unwrap_or("?"),
                        name_of(graph, &far.node),
                        far.port.as_deref().unwrap_or("a port it did not name"),
                        if l.kind == LinkKind::Cdp { "CDP" } else { "LLDP" },
                        name_of(graph, &far.node),
                        if l.kind == LinkKind::Cdp { "CDP" } else { "LLDP" },
                    ),
                    nodes: vec![near.node.clone(), far.node.clone()],
                });
            }
        }
    }
    graph.findings.extend(found);
}

/// The neighbours CDP, LLDP or a controller named that were not collected,
/// each with the address it is known at, which is where to collect it.
pub fn not_collected(graph: &mut Graph) {
    let mut names: Vec<(String, String)> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Neighbor)
        .map(|n| {
            let shown = match n.mgmt_ip.as_deref().filter(|ip| *ip != n.name) {
                Some(ip) => format!("{} ({ip})", n.name),
                None => n.name.clone(),
            };
            (shown, n.id.clone())
        })
        .collect();
    if names.is_empty() {
        return;
    }
    names.sort();
    const SHOWN: usize = 12;
    let mut list: Vec<String> = names.iter().take(SHOWN).map(|(n, _)| n.clone()).collect();
    if names.len() > SHOWN {
        list.push(format!("and {} more", names.len() - SHOWN));
    }
    graph.findings.push(Finding {
        kind: "neighbors_not_collected".into(),
        note: format!(
            "{} neighbour{} seen but not collected: {}",
            names.len(),
            if names.len() == 1 { " was" } else { "s were" },
            list.join(", ")
        ),
        nodes: names.into_iter().map(|(_, id)| id).collect(),
    });
}

/// One address on two boxes' routed ports, or one MAC on two boxes'
/// physical ports. An address every owner has on a VLAN interface or a
/// loopback is an anycast gateway or address, a virtual router's or a
/// cluster's MAC is shared by design, and the members of an HA pair share
/// both: none of those is reported.
pub fn duplicates(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    let dialect = dialects(devices, ids);
    let mut ha: BTreeSet<String> = BTreeSet::new();
    let mut vips: BTreeSet<String> = BTreeSet::new();
    let mut vrf_of: BTreeMap<(String, String), String> = BTreeMap::new();
    for d in devices {
        let Some(n) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        if d.rows("ha_pair").iter().any(|r| {
            !r.command.contains("switch")
                && !r.command.contains("stack")
                && !r.command.contains("virtual_chassis")
        }) {
            ha.insert(n.clone());
        }
        for r in d.rows("fhrp") {
            if let Some(v) = r.get("vip") {
                vips.insert(v.trim().to_string());
            }
        }
        for r in d.rows("ip_address") {
            if let Some(ip) = r.get("ip") {
                vrf_of.insert(
                    (
                        n.clone(),
                        ip.split('/').next().unwrap_or(ip).trim().to_string(),
                    ),
                    r.get("vrf").map(str::trim).unwrap_or("").to_string(),
                );
            }
        }
    }
    let class = |node: &str, iface: &str| {
        parse(dialect.get(node).copied().unwrap_or(Dialect::Other), iface).class
    };
    // (vrf, ip) → (node, interface)
    type Owners = BTreeMap<(String, String), Vec<(String, Option<String>)>>;
    let mut owners: Owners = BTreeMap::new();
    for n in graph.nodes.iter().filter(|n| n.kind == NodeKind::Collected) {
        for (ip, iface, _, _) in &n.addresses {
            if vips.contains(ip) || usable_address(ip).is_none() {
                continue;
            }
            let vrf = vrf_of
                .get(&(n.id.clone(), ip.clone()))
                .cloned()
                .unwrap_or_default();
            let list = owners.entry((vrf, ip.clone())).or_default();
            if !list.iter().any(|(o, _)| o == &n.id) {
                list.push((n.id.clone(), iface.clone()));
            }
        }
    }
    let mut out = Vec::new();
    for ((_, ip), list) in owners {
        if list.len() < 2 || list.iter().all(|(n, _)| ha.contains(n)) {
            continue;
        }
        let anycast = list.iter().all(|(n, i)| {
            i.as_deref()
                .is_some_and(|i| matches!(class(n, i), Class::Vlan | Class::Loopback))
        });
        if anycast {
            continue;
        }
        out.push(Finding {
            kind: "duplicate_address".into(),
            note: format!(
                "{ip} is on {}",
                list.iter()
                    .map(|(n, i)| format!("{} {}", name_of(graph, n), i.as_deref().unwrap_or("")))
                    .map(|s| s.trim().to_string())
                    .collect::<Vec<_>>()
                    .join(" and ")
            ),
            nodes: list.into_iter().map(|(n, _)| n).collect(),
        });
    }
    // MAC → (node, interface), physical ports only.
    let mut macs: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for d in devices {
        let Some(n) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        for r in d.rows("interface") {
            let (Some(m), Some(name)) = (r.get("mac").and_then(mac), r.get("name")) else {
                continue;
            };
            if is_virtual_router_mac(&m) || is_cluster_mac(&m) || class(n, name) != Class::Ethernet
            {
                continue;
            }
            let list = macs.entry(m).or_default();
            if !list.iter().any(|(o, _)| o == n) {
                list.push((n.clone(), name.to_string()));
            }
        }
    }
    for (m, list) in macs {
        if list.len() < 2 || list.iter().all(|(n, _)| ha.contains(n)) {
            continue;
        }
        let pretty = format!("{}.{}.{}", &m[0..4], &m[4..8], &m[8..12]);
        out.push(Finding {
            kind: "duplicate_mac".into(),
            note: format!(
                "{pretty} is on {}",
                list.iter()
                    .map(|(n, i)| format!("{} {i}", name_of(graph, n)))
                    .collect::<Vec<_>>()
                    .join(" and ")
            ),
            nodes: list.into_iter().map(|(n, _)| n).collect(),
        });
    }
    graph.findings.extend(out);
}

/// How far apart in time forwarding tables may be read before what they
/// say about one MAC may no longer agree.
pub const TABLES_APART_MS: i64 = 5 * 60_000;

/// Forwarding tables read far apart in time: a MAC that moved or aged out
/// between them is in two places or none, so the graph says when they were.
pub fn tables_apart(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    let mut at: Vec<(i64, &str)> = devices
        .iter()
        .filter_map(|d| {
            d.rows("mac_table")
                .iter()
                .filter_map(|r| r.at)
                .min()
                .map(|t| (t, d.device_id.as_str()))
        })
        .collect();
    at.sort();
    let (Some(first), Some(last)) = (at.first(), at.last()) else {
        return;
    };
    if last.0 - first.0 <= TABLES_APART_MS {
        return;
    }
    let minutes = (last.0 - first.0) / 60_000;
    let node = |d: &str| {
        ids.of_device
            .get(d)
            .cloned()
            .unwrap_or_else(|| d.to_string())
    };
    let name = |d: &str| {
        graph
            .node(&node(d))
            .map(|n| n.name.clone())
            .unwrap_or_else(|| d.to_string())
    };
    let note = format!("Forwarding tables were read {minutes} minutes apart ({} first, {} last): a MAC that moved or aged out between them may be placed in the wrong place or not at all", name(first.1), name(last.1));
    let mut nodes: Vec<String> = at.iter().map(|(_, d)| node(d)).collect();
    nodes.dedup();
    graph.findings.push(Finding {
        kind: "forwarding_tables_apart".into(),
        note,
        nodes,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_router_and_cluster_macs() {
        for m in [
            "0000.0c07.ac0a",
            "0000.0c9f.f00a",
            "00:00:5e:00:01:0a",
            "00:00:5e:00:02:0a",
            "0007.b400.0a01",
        ] {
            assert!(is_virtual_router_mac(m), "{m}");
        }
        for m in ["0000.5e00.5355", "0000.0c07.ab0a", "0000.0000.0001"] {
            assert!(!is_virtual_router_mac(m), "{m}");
        }
        assert!(is_cluster_mac("00:09:0f:09:00:01") && !is_cluster_mac("00:09:0f:00:00:01"));
    }

    #[test]
    fn only_a_routable_address_names_a_box() {
        for a in [
            "0.0.0.0",
            "127.0.0.1",
            "169.254.1.1",
            "::",
            "::1",
            "fe80::1",
            "255.255.255.255",
            "224.0.0.5",
            "not an address",
        ] {
            assert_eq!(usable_address(a), None, "{a}");
        }
        assert_eq!(usable_address(" 192.0.2.1 ").as_deref(), Some("192.0.2.1"));
        assert_eq!(
            usable_address("2001:db8::1").as_deref(),
            Some("2001:db8::1")
        );
    }
}
