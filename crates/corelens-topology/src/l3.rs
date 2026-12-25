//! Layer 3 and overlays, gated by broadcast domain. Two devices on a
//! point-to-point subnet (/30, /31, /126, /127) are a layer-3 link, as are
//! two alone on a larger one; three or more on a larger subnet (a user VLAN
//! with FHRP, a transit LAN) are one segment they all join, not a mesh of
//! every pair, with an adjacency only where a routing protocol or an FHRP
//! group says two of them talk. Each adjacency is confirmed by a routing
//! neighbour (1.0) or an ARP entry for the far address (0.7), or rests on
//! the subnet alone (0.4). An address two boxes both own (an FHRP virtual
//! address, anycast) joins neither to anything, except the members of an
//! HA pair, which share their addresses and stand on each subnet as one; an
//! FHRP virtual address counts only where it is the box's one address on
//! the subnet (a VRRP address owner); a tunnel's subnet is an overlay, not
//! a LAN; one subnet in two VRFs is two subnets; and a point-to-point
//! subnet on more than two boxes in one table is address space used twice,
//! linked only where a cable or a routing neighbour named unambiguously
//! joins the pair. A neighbour address or router ID more than one box owns
//! names none of them. Tunnels and VXLAN peers are overlay edges to
//! whichever node owns the far address.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::filters::dialects;
use crate::identity::Identities;
use crate::ifname::{parse, Class, Dialect};
use crate::model::*;

/// A subnet with room for two hosts and no more.
pub fn is_point_to_point(subnet: &str) -> bool {
    match subnet.split_once('/') {
        Some((a, l)) if a.contains(':') => l == "127" || l == "126",
        Some((_, l)) => l == "30" || l == "31",
        None => false,
    }
}

/// A tunnel, by the OS's own names where it is known and Cisco's otherwise.
fn is_tunnel(d: Dialect, iface: &str) -> bool {
    let d = if d == Dialect::Other { Dialect::Ios } else { d };
    parse(d, iface).class == Class::Tunnel
}

fn network(ip: &str, plen: u8) -> Option<String> {
    match ip.parse::<IpAddr>().ok()? {
        IpAddr::V4(a) => {
            if plen >= 32 {
                return None;
            }
            let mask = if plen == 0 {
                0
            } else {
                u32::MAX << (32 - plen)
            };
            Some(format!("{}/{plen}", Ipv4Addr::from(u32::from(a) & mask)))
        }
        IpAddr::V6(a) => {
            if plen >= 128 || a.segments()[0] & 0xffc0 == 0xfe80 {
                return None;
            }
            let mask = if plen == 0 {
                0
            } else {
                u128::MAX << (128 - plen)
            };
            Some(format!("{}/{plen}", Ipv6Addr::from(u128::from(a) & mask)))
        }
    }
}

pub(crate) fn is_mgmt(iface: Option<&str>) -> bool {
    let i = iface.unwrap_or("").to_ascii_lowercase();
    i.starts_with("mgmt")
        || i.starts_with("management")
        || i == "me0"
        || i == "fxp0"
        || i == "em0"
        || i == "vme"
        || i.starts_with("ma1")
        || i == "oob"
}

/// The VRF an address row names, the global table's many spellings as one.
fn vrf_word(v: Option<&str>) -> String {
    match v.map(str::trim).unwrap_or("").to_ascii_lowercase().as_str() {
        "" | "default" | "global" | "master" | "main" | "-" | "n/a" | "inet.0" => "default".into(),
        _ => v.unwrap().trim().to_string(),
    }
}

pub fn shared_subnets(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    let dialect = dialects(devices, ids);
    // (node, address) → VRF, from the rows, so one subnet in two
    // VRFs is two subnets.
    let mut vrf_of: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut vips: BTreeSet<String> = BTreeSet::new();
    // Members of a firewall or router HA pair (not a stack or a virtual
    // chassis, which are one node already).
    let mut ha: BTreeSet<String> = BTreeSet::new();
    // (node, an address its ARP table holds)
    let mut arp_seen: BTreeSet<(String, String)> = BTreeSet::new();
    for d in devices {
        let Some(node) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        if d.rows("ha_pair").iter().any(|r| {
            !r.command.contains("switch")
                && !r.command.contains("stack")
                && !r.command.contains("virtual_chassis")
        }) {
            ha.insert(node.clone());
        }
        for r in d.rows("ip_address") {
            if let Some(ip) = r.get("ip") {
                let ip = ip.split('/').next().unwrap_or(ip).trim().to_string();
                vrf_of.insert((node.clone(), ip), vrf_word(r.get("vrf")));
            }
        }
        for r in d.rows("fhrp") {
            if let Some(v) = r.get("vip") {
                vips.insert(v.trim().to_string());
            }
        }
        for r in d.rows("arp") {
            if let (Some(ip), Some(_)) = (r.get("ip"), r.get("mac").and_then(crate::ifname::mac)) {
                arp_seen.insert((node.clone(), ip.trim().to_string()));
            }
        }
    }
    let vrf = |node: &str, ip: &str| {
        vrf_of
            .get(&(node.to_string(), ip.to_string()))
            .cloned()
            .unwrap_or_else(|| "default".into())
    };
    // (vrf, address) → the nodes that own it.
    let mut owners: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for n in graph.nodes.iter().filter(|n| n.kind == NodeKind::Collected) {
        for (ip, _, _, _) in &n.addresses {
            owners
                .entry((vrf(&n.id, ip), ip.clone()))
                .or_default()
                .insert(n.id.clone());
        }
    }
    // An address owned by more than one box, all of them members of HA
    // pairs: the pair's own address, which each member answers for.
    let ha_shared = |o: &BTreeSet<String>| o.len() > 1 && o.iter().all(|n| ha.contains(n));
    // (vrf, subnet) → node → (interface, address)
    type Addr = (Option<String>, String);
    type OnSubnet = BTreeMap<(String, String), BTreeMap<String, Addr>>;
    let mut on: OnSubnet = BTreeMap::new();
    // FHRP virtual addresses a box lists as its own, used only where the
    // box has no other address on that subnet.
    let mut virtual_only: Vec<((String, String), String, Addr)> = Vec::new();
    for n in &graph.nodes {
        if n.kind != NodeKind::Collected {
            continue;
        }
        let d = dialect.get(&n.id).copied().unwrap_or(Dialect::Other);
        for (ip, iface, plen, _) in &n.addresses {
            let Some(p) = plen else { continue };
            if is_mgmt(iface.as_deref()) || iface.as_deref().is_some_and(|i| is_tunnel(d, i)) {
                continue;
            }
            let v = vrf(&n.id, ip);
            let Some(net) = network(ip, *p) else { continue };
            // An address two boxes own on a LAN is a virtual or anycast
            // address, unless the boxes are an HA pair's members. On a
            // point-to-point subnet it is address space used twice, which
            // the cables sort out below.
            if !is_point_to_point(&net)
                && owners
                    .get(&(v.clone(), ip.clone()))
                    .is_some_and(|o| o.len() > 1 && !ha_shared(o))
            {
                continue;
            }
            if vips.contains(ip) {
                virtual_only.push(((v, net), n.id.clone(), (iface.clone(), ip.clone())));
                continue;
            }
            on.entry((v, net))
                .or_default()
                .entry(n.id.clone())
                .or_insert_with(|| (iface.clone(), ip.clone()));
        }
    }
    for (key, node, addr) in virtual_only {
        on.entry(key).or_default().entry(node).or_insert(addr);
    }
    // The one collected box that owns an address: in the row's VRF when it
    // names one, in any table otherwise. An address more than one box owns
    // names none of them; one no collected box owns is looked up as any
    // other address is.
    let peer_of = |ip: &str, row_vrf: Option<&str>| -> Option<String> {
        let ip = ip.trim();
        let mut found: BTreeSet<&String> = BTreeSet::new();
        let mut any = false;
        for ((v, a), o) in &owners {
            if a != ip {
                continue;
            }
            any = true;
            if row_vrf.is_none_or(|rv| vrf_word(Some(rv)) == *v) {
                found.extend(o.iter());
            }
        }
        if !any {
            return ids.by_ip(ip).cloned();
        }
        let mut it = found.into_iter();
        match (it.next(), it.next()) {
            (Some(one), None) => Some(one.clone()),
            _ => None,
        }
    };
    // Who each node says it routes with: (node, neighbour ip) → protocol.
    let mut confirms: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for d in devices {
        let Some(node) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        for r in d.rows("routing_neighbor") {
            let proto = r.get("proto").unwrap_or("routing").to_string();
            let row_vrf = r.get("vrf").filter(|v| !v.trim().is_empty());
            for ip in [r.get("neighbor_ip"), r.get("neighbor_id")]
                .into_iter()
                .flatten()
            {
                if let Some(peer) = peer_of(ip, row_vrf).filter(|p| p != node) {
                    confirms
                        .entry((node.clone(), peer))
                        .or_default()
                        .insert(proto.clone());
                }
            }
        }
        // FHRP: two routers in one group on one VIP talk to each other.
        for r in d.rows("fhrp") {
            let proto = r.get("proto").unwrap_or("fhrp").to_string();
            for ip in [r.get("peer_ip")].into_iter().flatten() {
                if let Some(peer) = peer_of(ip, None).filter(|p| p != node) {
                    confirms
                        .entry((node.clone(), peer))
                        .or_default()
                        .insert(proto.clone());
                }
            }
        }
    }
    let cabled = |a: &str, b: &str| {
        graph
            .links
            .iter()
            .any(|l| (l.a.node == a && l.b.node == b) || (l.a.node == b && l.b.node == a))
    };
    let mut adjacencies = Vec::new();
    let mut segments = Vec::new();
    let mut findings = Vec::new();
    for ((vrf, net), members) in &on {
        let nodes: Vec<(&String, &(Option<String>, String))> = members.iter().collect();
        if nodes.len() < 2 {
            continue;
        }
        let p2p = is_point_to_point(net);
        // The boxes on the subnet, an HA pair's members sharing one address
        // counted once.
        let occupants = nodes
            .iter()
            .map(|(n, (_, ip))| {
                let o = owners.get(&(vrf.clone(), ip.clone()));
                if o.is_some_and(ha_shared) {
                    format!("ha:{ip}")
                } else {
                    (*n).clone()
                }
            })
            .collect::<BTreeSet<String>>()
            .len();
        let reused = p2p && occupants > 2;
        if reused {
            let names: Vec<String> = nodes
                .iter()
                .map(|(n, _)| graph.node(n).map(|x| x.name.clone()).unwrap_or_default())
                .collect();
            findings.push(Finding {
                kind: "address_space_reused".into(),
                note: format!("{net} is on {} devices in one routing table ({}): the same addresses are used twice, so only a pair a cable or a routing protocol joins is a link", nodes.len(), names.join(", ")),
                nodes: nodes.iter().map(|(n, _)| (*n).clone()).collect(),
            });
        }
        let segment = !p2p && occupants > 2;
        if segment {
            segments.push(L3Segment {
                vrf: (vrf != "default").then(|| vrf.clone()),
                subnet: net.clone(),
                members: nodes
                    .iter()
                    .map(|(n, (i, ip))| SegmentMember {
                        node: (*n).clone(),
                        iface: i.clone(),
                        ip: ip.clone(),
                    })
                    .collect(),
            });
        }
        for i in 0..nodes.len() {
            for j in i + 1..nodes.len() {
                let (a, (ai, aip)) = nodes[i];
                let (b, (bi, bip)) = nodes[j];
                // Two boxes answering for one address are not neighbours
                // across it.
                if aip == bip {
                    continue;
                }
                let mut by: BTreeSet<String> = BTreeSet::new();
                for k in [(a.clone(), b.clone()), (b.clone(), a.clone())] {
                    if let Some(p) = confirms.get(&k) {
                        by.extend(p.iter().cloned());
                    }
                }
                let routed = !by.is_empty();
                if (segment || reused) && !routed && !(reused && cabled(a, b)) {
                    continue;
                }
                let arp = arp_seen.contains(&(a.clone(), bip.clone()))
                    || arp_seen.contains(&(b.clone(), aip.clone()));
                if arp {
                    by.insert("arp".into());
                }
                adjacencies.push(L3Adjacency {
                    a: a.clone(),
                    a_if: ai.clone(),
                    b: b.clone(),
                    b_if: bi.clone(),
                    vrf: (vrf != "default").then(|| vrf.clone()),
                    subnet: net.clone(),
                    confidence: if routed {
                        1.0
                    } else if arp {
                        0.7
                    } else {
                        0.4
                    },
                    confirmed_by: by.into_iter().collect(),
                });
            }
        }
    }
    graph.l3.extend(adjacencies);
    graph.l3_segments.extend(segments);
    graph.findings.extend(findings);
}

/// Each tunnel a device reports, once. The rows that describe one tunnel —
/// its IKE gateway and SA, its IPsec SAs, its data-plane state — share
/// the device, the kind and the far end, and become one overlay; the
/// tunnel's own name is kept over its IKE gateway's or peer's, and an end
/// one row lacks is taken from another.
pub fn overlays(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    // Which overlays were named by an IKE row, so a tunnel's own name replaces it.
    let mut ike_named: Vec<bool> = vec![false; graph.overlays.len()];
    for d in devices {
        let Some(node) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        for r in d.rows("tunnel") {
            let cmd = r.command.as_str();
            let kind = if cmd.contains("nve") || cmd.contains("vxlan") || cmd.contains("evpn") {
                "vxlan"
            } else if cmd.contains("dmvpn") {
                "dmvpn"
            } else if cmd.contains("crypto")
                || cmd.contains("ipsec")
                || cmd.contains("vpn")
                || cmd.contains("ike")
            {
                "ipsec"
            } else if cmd.contains("sdwan")
                || cmd.contains("virtual_wan")
                || cmd.contains("control_connections")
                || cmd.contains("omp")
            {
                "sdwan"
            } else if cmd.contains("mpls") || cmd.contains("ldp") || cmd.contains("l2vpn") {
                "mpls"
            } else {
                "gre"
            };
            let remote = r
                .get("remote_ip")
                .map(|s| s.split(['/', ' ', ',']).next().unwrap_or(s).to_string());
            let peer = remote
                .as_deref()
                .and_then(|ip| ids.by_ip(ip))
                .cloned()
                .filter(|p| p != node);
            if remote.is_none() && peer.is_none() {
                continue;
            }
            let o = Overlay {
                a: node.clone(),
                b: peer,
                kind: kind.into(),
                name: r.get("name").map(str::to_string),
                local_ip: r.get("local_ip").map(str::to_string),
                remote_ip: remote,
            };
            let ike = r.get("kind").is_some_and(|k| k.eq_ignore_ascii_case("ike"));
            let same = graph.overlays.iter().position(|e| {
                e.a == o.a
                    && e.kind == o.kind
                    && e.b == o.b
                    && e.remote_ip == o.remote_ip
                    && (e.local_ip.is_none() || o.local_ip.is_none() || e.local_ip == o.local_ip)
            });
            match same {
                Some(i) => {
                    let e = &mut graph.overlays[i];
                    if e.local_ip.is_none() {
                        e.local_ip = o.local_ip;
                    }
                    if o.name.is_some() && (e.name.is_none() || (ike_named[i] && !ike)) {
                        e.name = o.name;
                        ike_named[i] = ike;
                    }
                }
                None => {
                    graph.overlays.push(o);
                    ike_named.push(ike);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn networks_and_what_is_not_one() {
        assert_eq!(network("192.0.2.9", 24).as_deref(), Some("192.0.2.0/24"));
        assert_eq!(network("192.0.2.9", 30).as_deref(), Some("192.0.2.8/30"));
        assert_eq!(network("192.0.2.9", 32), None);
        assert_eq!(network("2001:db8::1", 64).as_deref(), Some("2001:db8::/64"));
        assert_eq!(network("fe80::1", 64), None);
        assert!(is_mgmt(Some("mgmt0")) && is_mgmt(Some("fxp0")) && !is_mgmt(Some("Vlan10")));
        assert!(
            is_point_to_point("192.0.2.8/30")
                && is_point_to_point("192.0.2.8/31")
                && is_point_to_point("2001:db8::/127")
                && !is_point_to_point("192.0.2.0/29")
        );
        assert!(
            is_tunnel(Dialect::Ios, "Tunnel0")
                && is_tunnel(Dialect::Other, "Tu1")
                && is_tunnel(Dialect::Junos, "st0.1")
                && is_tunnel(Dialect::Panos, "tunnel.1")
        );
        assert!(
            !is_tunnel(Dialect::Ios, "GigabitEthernet0/0")
                && !is_tunnel(Dialect::Junos, "ge-0/0/0.0")
        );
    }
}
