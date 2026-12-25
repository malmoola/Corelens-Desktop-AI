//! The way out. A default route whose next hop is a public address leaves
//! the network for a provider's router: nobody's here to collect, heard by
//! no neighbour protocol (none crosses a provider's hand-off), and so on no
//! diagram unless the route itself puts it there. It is a node of its own
//! kind, known by its address alone, linked to the device whose default
//! route names it on the interface that device's own ARP table has the
//! address on, or, where no ARP entry says, on the interface of a default
//! route that has this next hop and no other.
//!
//! The same rule a crawl draws its ways out by, so the two agree: a next
//! hop a collected device owns is that device, and one a neighbour is
//! already known at, by its address or by the MAC an ARP table has for
//! it, is that neighbour: a device the run collected is never drawn again,
//! and a neighbour this device is already linked to is left as it is; one
//! only another device heard is linked to with the default route. The IPv4
//! default route of the global routing table only, as a crawl reads it, and
//! of each virtual domain or context of a firewall, which is one of its own.

use std::collections::BTreeSet;

use crate::identity::{never_identifies, written_mac, Identities};
use crate::ifname::mac;
use crate::links::Ports;
use crate::model::*;

/// Whether an address is a provider's: public, as a crawl judges it.
pub fn is_the_providers(address: &str) -> bool {
    corelens_discover::filter::is_public_ip(address)
}

pub fn ways_out(devices: &[&DeviceIn], graph: &mut Graph, ids: &mut Identities) {
    let ports = Ports::of(devices, ids);
    // Every MAC any ARP table has for an address.
    let macs_at = |address: &str| -> BTreeSet<String> {
        devices
            .iter()
            .flat_map(|d| d.rows("arp"))
            .filter(|r| r.get("ip").map(str::trim) == Some(address))
            .filter_map(|r| r.get("mac").and_then(mac))
            .collect()
    };
    for d in devices {
        let Some(from) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        let mut defaults: Vec<(NodeRoute, String)> = d
            .rows("route")
            .iter()
            .filter_map(|r| Some((crate::identity::route_of(r)?, r.command.clone())))
            .filter(|(r, _)| r.is_way_out())
            .collect();
        // A switch that does not route sends to the gateway it is set with.
        if defaults.is_empty() {
            if let Some((gateway, command)) = crate::identity::stated_gateway(d) {
                let route = NodeRoute {
                    vrf: None,
                    own_context: false,
                    prefix: "0.0.0.0/0".into(),
                    proto: "static".into(),
                    next_hops: vec![gateway.to_string()],
                    interface: None,
                    ad: None,
                    metric: None,
                };
                defaults.push((route, command.to_string()));
            }
        }
        let mut seen_hops: BTreeSet<String> = BTreeSet::new();
        for (route, command) in &defaults {
            for hop in &route.next_hops {
                let hop = hop.trim();
                if !is_the_providers(hop) || !seen_hops.insert(hop.to_string()) {
                    continue;
                }
                let macs = macs_at(hop);
                // What the graph already has at this address or under its
                // MAC, the ways out drawn so far apart.
                let is_a_way_out =
                    |id: &String| graph.node(id).is_some_and(|n| n.kind == NodeKind::WayOut);
                let already: Option<String> = ids
                    .by_ip(hop)
                    .filter(|id| !is_a_way_out(id))
                    .or_else(|| {
                        macs.iter()
                            .filter_map(|m| ids.by_mac(m))
                            .find(|id| !is_a_way_out(id))
                    })
                    .cloned();
                // A device of the run is that device; a neighbour this
                // device is linked to already is drawn by that link.
                if let Some(other) = &already {
                    let collected = graph
                        .node(other)
                        .is_some_and(|n| n.kind == NodeKind::Collected);
                    let linked = graph.links.iter().any(|l| {
                        (l.a.node == from && &l.b.node == other)
                            || (&l.a.node == other && l.b.node == from)
                    });
                    if collected || linked || other == &from {
                        continue;
                    }
                }
                // Where the device itself has the address: its ARP entry.
                let entry = d
                    .rows("arp")
                    .iter()
                    .find(|r| r.get("ip").map(str::trim) == Some(hop));
                let arp_interface = entry.and_then(|r| r.get("interface")).map(|i| {
                    // An ASA's ARP table names the port by its nameif.
                    crate::inferred::nameif_port(d, i).unwrap_or_else(|| i.to_string())
                });
                let interface = arp_interface
                    .clone()
                    .or_else(|| {
                        defaults
                            .iter()
                            .find(|(r, _)| r.next_hops.len() == 1 && r.next_hops[0].trim() == hop)
                            .and_then(|(r, _)| r.interface.clone())
                    })
                    .map(|i| ports.spelled(&from, &i));
                // A neighbour only another device heard is the router the
                // default route leaves for: linked to, not drawn again.
                let id = already.clone().unwrap_or_else(|| format!("w-{hop}"));
                // A virtual router's MAC is whichever router is active,
                // and a MAC another node has is that node's.
                let own_macs: BTreeSet<String> = macs
                    .iter()
                    .filter(|m| !never_identifies(m) && ids.by_mac(m).is_none())
                    .cloned()
                    .collect();
                match graph.nodes.iter_mut().find(|n| n.id == id) {
                    Some(_) if already.is_some() => {}
                    Some(n) => {
                        n.macs.extend(own_macs);
                        let known = n.clone();
                        ids.index(&known);
                    }
                    None => {
                        let node = Node {
                            id: id.clone(),
                            name: hop.to_string(),
                            kind: NodeKind::WayOut,
                            os: None,
                            role: Some("router".into()),
                            model: None,
                            version: None,
                            serials: BTreeSet::new(),
                            macs: own_macs,
                            addresses: vec![(hop.to_string(), None, None, true)],
                            mgmt_ip: Some(hop.to_string()),
                            stack_kind: None,
                            members: Vec::new(),
                            pair: None,
                            device_ids: Vec::new(),
                            platform: None,
                            capabilities: Vec::new(),
                            routes: Vec::new(),
                        };
                        ids.index(&node);
                        graph.nodes.push(node);
                    }
                }
                let name = graph
                    .node(&from)
                    .map(|n| n.name.clone())
                    .unwrap_or_else(|| d.device_id.clone());
                let mut evidence = vec![Evidence {
                    device: d.device_id.clone(),
                    command: command.clone(),
                    note: format!(
                        "The default route of {name} leaves by {hop}{}, a public address: the provider's router, drawn as the way out and not collected",
                        interface
                            .as_deref()
                            .map(|i| format!(" on {i}"))
                            .unwrap_or_default()
                    ),
                }];
                if let (Some(r), Some(i)) = (entry, arp_interface.as_deref()) {
                    evidence.push(Evidence {
                        device: d.device_id.clone(),
                        command: r.command.clone(),
                        note: format!(
                            "The ARP table of {name} has {hop} on {i}{}",
                            r.get("mac")
                                .map(|m| format!(" at {}", written_mac(m)))
                                .unwrap_or_default()
                        ),
                    });
                }
                match graph.links.iter_mut().find(|l| {
                    l.kind == LinkKind::DefaultRoute && l.a.node == from && l.b.node == id
                }) {
                    Some(l) => {
                        l.a.port = l.a.port.take().or(interface);
                        l.evidence.extend(evidence);
                    }
                    None => graph.links.push(Link {
                        a: End {
                            node: from.clone(),
                            port: interface,
                        },
                        b: End {
                            node: id,
                            port: None,
                        },
                        kind: LinkKind::DefaultRoute,
                        confidence: 0.7,
                        both_directions: false,
                        bundle: None,
                        evidence,
                    }),
                }
            }
        }
    }
}
