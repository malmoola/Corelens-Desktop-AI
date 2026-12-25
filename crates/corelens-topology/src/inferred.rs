//! Placing what does not announce itself (the spec's non-LLDP devices). A
//! box with no CDP/LLDP link — an ASA, an unmanaged switch's clients — is
//! placed where its MAC is learned: of every switch port that learned it,
//! the one with the fewest MACs behind it is its own (the others are
//! transit), and the link is drawn as inferred at 0.6 with the MAC-table row
//! as its evidence. A port with a crowd behind it and nobody announcing is an
//! unknown switch; a port with exactly one stranger is an endpoint. Each
//! endpoint says how it was placed (`Sighting`): by a forwarding table on
//! a switch port, by an ARP table on the interface whose network it is in,
//! as a wireless client where a controller's own list says it is one, or
//! by a firewall's own list of the hosts it serves where no table has it.

use std::collections::{BTreeMap, BTreeSet};

use crate::identity::Identities;
use crate::ifname::{canonical, key, mac};
use crate::links::Ports;
use crate::model::*;

/// Ports whose MACs are not a device plugged in: the CPU, the router, a VLAN
/// interface, a stack or fabric port.
fn not_a_cable(port: &str) -> bool {
    let p = port.to_ascii_lowercase();
    p.is_empty()
        || p.starts_with("cpu")
        || p.starts_with("router")
        || p.starts_with("sup")
        || p.starts_with("vlan")
        || p.starts_with("vl") && p[2..].chars().all(|c| c.is_ascii_digit())
        || p == "drop"
        || p.starts_with("switch")
        || p.starts_with("stack")
        || corelens_discover::mac_table::is_tunnel_port(&p)
        || p.starts_with("vpc-peer")
        || p.contains("peer-link")
}

/// The physical port an ASA's `nameif` stands for, from its `show nameif`
/// rows (`inside` → `GigabitEthernet1/2`); `None` when `name` is no nameif.
pub(crate) fn nameif_port(d: &DeviceIn, name: &str) -> Option<String> {
    if d.rows("interface")
        .iter()
        .any(|r| r.get("name").is_some_and(|n| key(n) == key(name)))
    {
        return None;
    }
    d.rows("fw_zone")
        .iter()
        .filter(|r| r.get("name").is_some_and(|n| n.eq_ignore_ascii_case(name)))
        .find_map(|r| {
            r.get("interfaces")?
                .split([',', ' '])
                .map(str::trim)
                .find(|i| !i.is_empty() && !i.eq_ignore_ascii_case(name))
                .map(str::to_string)
        })
}

/// How many distinct MACs make a crowd rather than a device.
pub const CROWD: usize = 3;

pub fn mac_placements(devices: &[&DeviceIn], graph: &mut Graph, ids: &mut Identities) {
    // Ports that already carry a CDP/LLDP link: their MACs are the far side's world.
    let mut linked: BTreeSet<(String, String)> = BTreeSet::new();
    let mut has_link: BTreeSet<String> = BTreeSet::new();
    for l in &graph.links {
        // The way out is no cable anyone heard: it leaves its device's
        // port as it was, and is itself placed nowhere by its MAC.
        if !l.kind.is_cable() {
            has_link.insert(l.b.node.clone());
            continue;
        }
        for e in [&l.a, &l.b] {
            has_link.insert(e.node.clone());
            if let Some(p) = &e.port {
                linked.insert((e.node.clone(), key(p)));
            }
            if let Some(b) = &l.bundle {
                for (x, y) in &b.members {
                    linked.insert((l.a.node.clone(), key(x)));
                    linked.insert((l.b.node.clone(), key(y)));
                }
            }
        }
    }
    // Every ARP table, for putting an address to a MAC: the first address
    // listed for it, unless one of its addresses is where a collected
    // device sends traffic on to. That MAC is a router's, and whatever
    // other address is seen under it is a host beyond the router, whose
    // frames arrive with the router's MAC.
    let next_hops: BTreeSet<&str> = graph
        .nodes
        .iter()
        .flat_map(|n| n.routes.iter())
        .flat_map(|r| r.next_hops.iter().map(String::as_str))
        .collect();
    let mut ip_of: BTreeMap<String, String> = BTreeMap::new();
    for d in devices {
        for r in d.rows("arp") {
            if let (Some(m), Some(ip)) = (r.get("mac").and_then(mac), r.get("ip")) {
                let ip = ip.trim();
                match ip_of.get(&m) {
                    None => {
                        ip_of.insert(m, ip.to_string());
                    }
                    Some(known)
                        if next_hops.contains(ip) && !next_hops.contains(known.as_str()) =>
                    {
                        ip_of.insert(m, ip.to_string());
                    }
                    Some(_) => {}
                }
            }
        }
    }
    let ports = Ports::of(devices, ids);
    // A MAC that is one interface's own, on one collected box: (node, port).
    // A MAC a box uses on several interfaces (a router's one MAC) names the
    // box but no port.
    let mut owner_port: BTreeMap<String, Option<(String, String)>> = BTreeMap::new();
    for d in devices {
        let Some(node) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        for r in d.rows("interface") {
            let (Some(m), Some(name)) = (r.get("mac").and_then(mac), r.get("name")) else {
                continue;
            };
            if not_a_cable(name) {
                continue;
            }
            match owner_port.get(&m) {
                None => {
                    owner_port.insert(m, Some((node.clone(), canonical(name))));
                }
                Some(Some((n, p))) if *n == node && key(p) == key(name) => {}
                _ => {
                    owner_port.insert(m, None);
                }
            }
        }
    }
    // PAN-OS's `show system info` gives the management port's MAC (and its
    // address), not a chassis MAC: that MAC is the port named `management`.
    for d in devices.iter().filter(|d| d.os.as_deref() == Some("panos")) {
        let Some(node) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        for r in d.rows("device") {
            if let Some(m) = r.get("base_mac").and_then(mac) {
                owner_port
                    .entry(m)
                    .or_insert_with(|| Some((node.clone(), "management".into())));
            }
        }
    }
    let far_port = |m: &str, node: &str| {
        owner_port
            .get(m)
            .cloned()
            .flatten()
            .filter(|(n, _)| n == node)
            .map(|(_, p)| p)
    };
    // (switch node, port) → MACs behind it, with the row that said so.
    struct Seen {
        port: String,
        vlan: Option<String>,
        command: String,
        device: String,
    }
    // A port whose neighbour is an end system that sends CDP or LLDP — a
    // hypervisor, a phone — is an edge port: what is learned there is behind
    // that system, not at the far end of a cable to another switch.
    let mut edge_neighbors: BTreeMap<(String, String), String> = BTreeMap::new();
    for l in &graph.links {
        for (me, far) in [(&l.a, &l.b), (&l.b, &l.a)] {
            let (Some(mine), Some(n)) = (&me.port, graph.node(&far.node)) else {
                continue;
            };
            if graph
                .node(&me.node)
                .is_some_and(|x| x.kind == NodeKind::Collected)
                && n.kind == NodeKind::Neighbor
                && is_end_system(n)
            {
                edge_neighbors.insert((me.node.clone(), key(mine)), n.id.clone());
            }
        }
    }
    let uplink = |sw: &String, port: &str| {
        linked.contains(&(sw.clone(), key(port)))
            && !edge_neighbors.contains_key(&(sw.clone(), key(port)))
    };
    // A port that leads to a switch or access point nobody collected: what
    // is learned only there is behind that neighbour.
    let mut beyond: BTreeMap<(String, String), String> = BTreeMap::new();
    for l in &graph.links {
        for (me, far) in [(&l.a, &l.b), (&l.b, &l.a)] {
            let Some(n) = graph.node(&far.node) else {
                continue;
            };
            if !graph
                .node(&me.node)
                .is_some_and(|x| x.kind == NodeKind::Collected)
                || n.kind != NodeKind::Neighbor
                || is_end_system(n)
            {
                continue;
            }
            let mine = me.port.iter().cloned().chain(l.bundle.iter().flat_map(|b| {
                b.members.iter().map(|(x, y)| {
                    if me.node == l.a.node {
                        x.clone()
                    } else {
                        y.clone()
                    }
                })
            }));
            for p in mine {
                beyond.insert((me.node.clone(), key(&p)), n.id.clone());
            }
        }
    }
    // A port that leads to a collected router or firewall whose own
    // forwarding table was not read (it has none, or bridges nothing): what
    // is learned only there is on that box's side of the cable, at the
    // interface its ARP table has the MAC on.
    // router node → MAC → the interface its ARP table names.
    let mut arp_of_router: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for d in devices {
        if !matches!(d.role.as_deref(), Some("firewall") | Some("router"))
            || !d.rows("mac_table").is_empty()
        {
            continue;
        }
        let Some(node) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        let arp = arp_of_router.entry(node).or_default();
        for r in d.rows("arp") {
            if let (Some(m), Some(i)) = (r.get("mac").and_then(mac), r.get("interface")) {
                arp.entry(m).or_insert_with(|| i.to_string());
            }
        }
    }
    let mut towards_router: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for l in &graph.links {
        for (me, far) in [(&l.a, &l.b), (&l.b, &l.a)] {
            if !arp_of_router.contains_key(&far.node) {
                continue;
            }
            let mine = me.port.iter().cloned().chain(l.bundle.iter().flat_map(|b| {
                b.members.iter().map(|(x, y)| {
                    if me.node == l.a.node {
                        x.clone()
                    } else {
                        y.clone()
                    }
                })
            }));
            for p in mine {
                towards_router
                    .entry((me.node.clone(), key(&p)))
                    .or_default()
                    .insert(far.node.clone());
            }
        }
    }
    let mut behind: BTreeMap<(String, String), BTreeMap<String, Seen>> = BTreeMap::new();
    // Where a MAC was learned on a port that leads to another switch, and
    // its VLAN there.
    let mut transit: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut transit_vlan: BTreeMap<String, Option<String>> = BTreeMap::new();
    for d in devices {
        let Some(sw) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        let own: BTreeSet<String> = graph.node(&sw).map(|n| n.macs.clone()).unwrap_or_default();
        for r in d.rows("mac_table") {
            let (Some(m), Some(port)) = (r.get("mac").and_then(mac), r.first("interface")) else {
                continue;
            };
            if not_a_cable(&port) {
                continue;
            }
            // The port by the name the device's own interface table has
            // for it: a forwarding table abbreviates (`XGE1/0/1`) what a
            // neighbour protocol writes in full, and the cabled port is
            // known by the full name.
            let port = ports.spelled(&sw, &port);
            let port = port.as_str();
            // A MAC shared by design (a virtual router's, a cluster's, a vPC
            // domain's) is whichever box is active: it names no host.
            if not_a_cable(port) || own.contains(&m) || crate::identity::never_identifies(&m) {
                continue;
            }
            let t = r.get("type").unwrap_or("").to_ascii_lowercase();
            if t.contains("static") && !t.contains("dynamic") && !t.contains("learn") {
                continue;
            }
            if uplink(&sw, port) {
                transit_vlan
                    .entry(m.clone())
                    .or_insert_with(|| r.get("vlan").map(str::to_string));
                let seen = transit.entry(m).or_default();
                let at = (sw.clone(), port.to_string());
                if !seen.contains(&at) {
                    seen.push(at);
                }
                continue;
            }
            behind
                .entry((sw.clone(), key(port)))
                .or_default()
                .entry(m)
                .or_insert(Seen {
                    port: port.to_string(),
                    vlan: r.get("vlan").map(str::to_string),
                    command: r.command.clone(),
                    device: d.device_id.clone(),
                });
        }
    }
    // Known boxes, each at the quietest port where it is seen: once per
    // interface of its own whose MAC was learned (that interface not
    // already cabled by CDP/LLDP), or, where the MAC names no interface,
    // once for the box, and only if nothing else links it.
    // (box, its port) → (MACs on the switch port, (switch, port), the MAC, the box's port).
    type Placed = (usize, (String, String), String, Option<String>);
    let mut best: BTreeMap<(String, String), Placed> = BTreeMap::new();
    for ((sw, pk), macs) in &behind {
        for m in macs.keys() {
            let Some(node) = ids.by_mac(m).cloned() else {
                continue;
            };
            if node == *sw {
                continue;
            }
            let port = far_port(m, &node);
            match &port {
                Some(p) if linked.contains(&(node.clone(), key(p))) => continue,
                None if has_link.contains(&node) => continue,
                _ => {}
            }
            let slot = (node.clone(), port.as_deref().map(key).unwrap_or_default());
            let pop = macs.len();
            let better = best.get(&slot).map(|(p, _, _, _)| pop < *p).unwrap_or(true);
            if better {
                best.insert(slot, (pop, (sw.clone(), pk.clone()), m.clone(), port));
            }
        }
    }
    // One box's port learned without a port and with one is the same cable once.
    let named: BTreeSet<String> = best
        .keys()
        .filter(|(_, p)| !p.is_empty())
        .map(|(n, _)| n.clone())
        .collect();
    best.retain(|(n, p), _| !p.is_empty() || !named.contains(n));
    for ((node, _), (pop, (sw, pk), m, port)) in &best {
        let seen = &behind[&(sw.clone(), pk.clone())][m];
        graph.links.push(Link {
            a: End { node: sw.clone(), port: Some(seen.port.clone()) },
            b: End { node: node.clone(), port: port.clone() },
            kind: LinkKind::InferredMac,
            confidence: 0.6,
            both_directions: false,
            bundle: None,
            evidence: vec![Evidence {
                device: seen.device.clone(),
                command: seen.command.clone(),
                note: format!("MAC {m} of {} learned on {}{} ({pop} MAC{} on that port); no CDP/LLDP neighbour there", name(graph, node), seen.port, seen.vlan.as_deref().map(|v| format!(" in VLAN {v}")).unwrap_or_default(), if *pop == 1 { "" } else { "s" }),
            }],
        });
    }
    // A routed port learns no MACs, but its ARP entry for the far end does:
    // a box's own interface MAC, in the ARP table of another box's physical
    // port, is a cable between those two ports. A port whose ARP table
    // holds two neighbours or more, known boxes or not, is on a shared
    // segment (a management VLAN through a switch): a cable joins one
    // neighbour, so none is drawn from it this way.
    let mut neighbours_on: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for d in devices {
        let Some(me) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        for r in d.rows("arp") {
            let (Some(m), Some(iface)) = (r.get("mac").and_then(mac), r.get("interface")) else {
                continue;
            };
            if ids.by_mac(&m) == Some(me) {
                continue;
            }
            let physical = nameif_port(d, iface);
            let iface = ports.spelled(me, physical.as_deref().unwrap_or(iface));
            neighbours_on
                .entry((me.clone(), key(&iface)))
                .or_default()
                .insert(m);
        }
    }
    let mut cabled: BTreeSet<(String, String)> = linked.clone();
    for l in graph.links.iter().filter(|l| l.kind.is_cable()) {
        for e in [&l.a, &l.b] {
            if let Some(p) = &e.port {
                cabled.insert((e.node.clone(), key(p)));
            }
        }
    }
    for d in devices {
        let Some(me) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        for r in d.rows("arp") {
            let (Some(m), Some(iface)) = (r.get("mac").and_then(mac), r.get("interface")) else {
                continue;
            };
            // An ASA's ARP table names the port by its nameif (`inside`).
            let physical = nameif_port(d, iface);
            let iface = physical.as_deref().unwrap_or(iface);
            let il = iface.to_ascii_lowercase();
            if not_a_cable(iface)
                || [
                    "bvi", "bdi", "irb", "loopback", "lo", "tunnel", "nve", "dialer", "virtual",
                ]
                .iter()
                .any(|v| il.starts_with(v))
                || il.contains('.')
            {
                continue;
            }
            let Some(Some((far, far_if))) = owner_port.get(&m).cloned() else {
                continue;
            };
            // The port by the device's own name for it, as the cables are.
            let named = ports.spelled(&me, iface);
            if far == me
                || cabled.contains(&(me.clone(), key(&named)))
                || cabled.contains(&(far.clone(), key(&far_if)))
                || neighbours_on
                    .get(&(me.clone(), key(&named)))
                    .is_some_and(|n| n.len() > 1)
            {
                continue;
            }
            cabled.insert((me.clone(), key(&named)));
            cabled.insert((far.clone(), key(&far_if)));
            graph.links.push(Link {
                a: End {
                    node: me.clone(),
                    port: Some(named.clone()),
                },
                b: End {
                    node: far.clone(),
                    port: Some(far_if.clone()),
                },
                kind: LinkKind::InferredMac,
                confidence: 0.6,
                both_directions: false,
                bundle: None,
                evidence: vec![Evidence {
                    device: d.device_id.clone(),
                    command: r.command.clone(),
                    note: format!(
                        "ARP on routed port {named}: {} is {m}, the MAC of {} {far_if}",
                        r.get("ip").unwrap_or("?"),
                        name(graph, &far)
                    ),
                }],
            });
        }
    }
    // What remains: each MAC no box claims is placed once, at its edge
    // port — of every port that learned it and leads to no other switch,
    // the one with the fewest MACs, and between ports alike the one on the
    // switch farthest from the spanning-tree root (or, without one, from
    // the routers). A known box placed on a port does not hide the
    // strangers beside it — they are behind the same unmanaged switch.
    let depth = depths(devices, graph, ids);
    // MAC → (MACs on the port, farther first, (switch, port)).
    type Rank<'a> = (usize, std::cmp::Reverse<usize>, &'a (String, String));
    let mut place: BTreeMap<&String, Rank> = BTreeMap::new();
    for (at, macs) in &behind {
        for m in macs.keys().filter(|m| ids.by_mac(m).is_none()) {
            let rank = (
                macs.len(),
                std::cmp::Reverse(depth.get(&at.0).copied().unwrap_or(0)),
                at,
            );
            if place
                .get(m)
                .is_none_or(|old| (rank.0, rank.1) < (old.0, old.1))
            {
                place.insert(m, rank);
            }
        }
    }
    let mut on_port: BTreeMap<&(String, String), Vec<(&String, &Seen)>> = BTreeMap::new();
    for (m, (_, _, at)) in &place {
        on_port.entry(*at).or_default().push((*m, &behind[*at][*m]));
    }
    let mut unknown = Vec::new();
    for ((sw, pk), strangers) in on_port {
        for (m, s) in &strangers {
            graph.endpoints.push(Endpoint {
                switch: sw.clone(),
                port: s.port.clone(),
                mac: (*m).clone(),
                ip: ip_of.get(*m).cloned(),
                vlan: s.vlan.clone(),
                randomized: locally_administered(m),
                source: Sighting::MacTable,
                access_point: None,
            });
        }
        // A crowd behind a port that no end system announces is something
        // unmanaged: a hypervisor where most of its MACs are virtual
        // machines', an unmanaged switch otherwise.
        if strangers.len() < CROWD {
            continue;
        }
        if let Some(host) = edge_neighbors.get(&(sw.clone(), pk.clone())) {
            if strangers.iter().filter(|(m, _)| is_vm_mac(m)).count() * 2 > strangers.len() {
                if let Some(n) = graph.nodes.iter_mut().find(|n| &n.id == host) {
                    n.role = Some("hypervisor".into());
                }
            }
            continue;
        }
        let (_, first) = strangers[0];
        let hypervisor =
            strangers.iter().filter(|(m, _)| is_vm_mac(m)).count() * 2 > strangers.len();
        let id = format!("u-{sw}-{pk}");
        let what = if hypervisor {
            "Hypervisor"
        } else {
            "Unknown switch"
        };
        unknown.push((
            Node {
                id: id.clone(),
                name: format!("{what} on {} {}", name(graph, sw), first.port),
                kind: NodeKind::UnknownSwitch,
                os: None,
                role: Some(if hypervisor { "hypervisor" } else { "switch" }.into()),
                model: None,
                version: None,
                serials: BTreeSet::new(),
                macs: BTreeSet::new(),
                addresses: Vec::new(),
                mgmt_ip: None,
                stack_kind: None,
                members: Vec::new(),
                pair: None,
                device_ids: Vec::new(),
                platform: None,
                capabilities: Vec::new(),
                routes: Vec::new(),
            },
            Link {
                a: End { node: sw.clone(), port: Some(first.port.clone()) },
                b: End { node: id, port: None },
                kind: LinkKind::InferredMac,
                confidence: 0.6,
                both_directions: false,
                bundle: None,
                evidence: vec![Evidence {
                    device: first.device.clone(),
                    command: first.command.clone(),
                    note: if hypervisor {
                        format!("{} MACs learned on {} and no CDP/LLDP neighbour there, most of them virtual machines': a hypervisor is behind it", strangers.len(), first.port)
                    } else {
                        format!("{} MACs learned on {} and no CDP/LLDP neighbour there: something unmanaged is behind it", strangers.len(), first.port)
                    },
                }],
            },
        ));
    }
    for (n, l) in unknown {
        graph.nodes.push(n);
        graph.links.push(l);
    }
    let wireless = wireless_macs(devices);
    // A MAC learned only where one switch leads to another. Where one of
    // those ports leads to a neighbour nobody collected, it is behind that
    // neighbour (the farthest of them), on a port nobody read. Where one
    // leads to a collected router or firewall that has the MAC in its ARP
    // table, it is on that box's interface. Otherwise the switch it hangs
    // off did not report it, and the way there is not where it is.
    for (m, seen_on) in transit {
        if place.contains_key(&m) || ids.by_mac(&m).is_some() {
            continue;
        }
        let neighbour = seen_on
            .iter()
            .filter_map(|(sw, p)| beyond.get(&(sw.clone(), key(p))))
            .max_by_key(|n| (depth.get(*n).copied().unwrap_or(0), std::cmp::Reverse(*n)))
            .cloned();
        match neighbour {
            Some(n) => {
                let randomized = locally_administered(&m);
                let vlan = transit_vlan.get(&m).cloned().flatten();
                // Which of the neighbour's ports is not known. A host a
                // controller's own list has on a wireless network is
                // there, by that network's name where the list gives it.
                let (port, source) = match wireless.get(&m) {
                    Some(network) => (network.clone().unwrap_or_default(), Sighting::Wireless),
                    None => (String::new(), Sighting::MacTable),
                };
                graph.endpoints.push(Endpoint {
                    switch: n,
                    port,
                    ip: ip_of.get(&m).cloned(),
                    mac: m,
                    vlan,
                    randomized,
                    source,
                    access_point: None,
                });
            }
            None => {
                // The same answer whichever switch's table was read first.
                let routed = seen_on
                    .iter()
                    .filter_map(|(sw, p)| towards_router.get(&(sw.clone(), key(p))))
                    .flatten()
                    .filter_map(|router| {
                        let iface = arp_of_router.get(router)?.get(&m)?;
                        Some((router.clone(), iface.clone()))
                    })
                    .min();
                match routed {
                    Some((router, iface)) => {
                        let randomized = locally_administered(&m);
                        let vlan = transit_vlan.get(&m).cloned().flatten();
                        let source = by_arp(&wireless, &m);
                        graph.endpoints.push(Endpoint {
                            switch: router,
                            port: iface,
                            ip: ip_of.get(&m).cloned(),
                            mac: m,
                            vlan,
                            randomized,
                            source,
                            access_point: None,
                        });
                    }
                    None => graph.unplaced.push(Unplaced {
                        ip: ip_of.get(&m).cloned(),
                        mac: m,
                        seen_on,
                    }),
                }
            }
        }
    }
    wireless_clients(devices, graph, ids, &ip_of);
    behind_routers(devices, graph, ids, &wireless);
    listed_hosts(devices, graph, ids, &wireless, &ip_of);
    on_access_points(devices, graph, ids);
}

/// The MACs a collected device's own list of hosts has on a wireless
/// network, each with the network's name where a row gives it: a row that
/// says it was seen over wireless, or that names the network (`ssid`) the
/// host joined, as a firewall's lease list does for the clients of the
/// access points it runs. Of two names for one MAC, the first device's.
fn wireless_macs(devices: &[&DeviceIn]) -> BTreeMap<String, Option<String>> {
    let mut out: BTreeMap<String, Option<String>> = BTreeMap::new();
    for d in devices {
        for r in d.rows("endpoint") {
            let network = r
                .extra
                .get("ssid")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let over_wireless = r
                .get("seen_via")
                .is_some_and(|v| v.to_ascii_lowercase().contains("wireless"));
            if !(over_wireless || network.is_some()) {
                continue;
            }
            let Some(m) = r.get("mac").and_then(mac) else {
                continue;
            };
            let known = out.entry(m).or_default();
            if known.is_none() {
                *known = network.map(str::to_string);
            }
        }
    }
    out
}

/// How a host that an ARP table has on an interface was placed: by that
/// table, unless a controller's own list has the MAC on a wireless
/// network, which the interface is then the network of.
fn by_arp(wireless: &BTreeMap<String, Option<String>>, m: &str) -> Sighting {
    if wireless.contains_key(m) {
        Sighting::Wireless
    } else {
        Sighting::Arp
    }
}

/// A neighbour that ends the network rather than carrying it on: a
/// hypervisor, a phone, a host. A switch, router or access point is not,
/// whatever it calls itself: an access point that tells CDP it is a
/// `Switch Host` still has its clients behind it.
fn is_end_system(n: &Node) -> bool {
    let p = n.platform.as_deref().unwrap_or("").to_ascii_lowercase();
    if is_hypervisor_platform(&p) {
        return true;
    }
    if matches!(
        n.role.as_deref(),
        Some("ap" | "switch" | "access_switch" | "l3_switch" | "router" | "firewall" | "wlc")
    ) {
        return false;
    }
    // CDP prints its capabilities as words with spaces between, and the
    // row keeps them as one item: each word is a capability.
    let caps: Vec<String> = n
        .capabilities
        .iter()
        .flat_map(|c| c.split_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    !caps.is_empty()
        && caps.iter().all(|c| {
            c.contains("host")
                || c.contains("phone")
                || c == "h"
                || c == "p"
                || c.contains("station")
        })
}

fn is_hypervisor_platform(p: &str) -> bool {
    [
        "vmware", "esx", "hyper-v", "proxmox", "kvm", "xen", "nutanix",
    ]
    .iter()
    .any(|w| p.contains(w))
}

/// A virtual machine's MAC, by the prefixes hypervisors assign from:
/// VMware (00:50:56, 00:0c:29, 00:05:69), Hyper-V (00:15:5d), Xen
/// (00:16:3e), and QEMU/KVM's convention 52:54:00.
pub fn is_vm_mac(m: &str) -> bool {
    mac(m).is_some_and(|m| {
        ["005056", "000c29", "000569", "00155d", "00163e", "525400"]
            .iter()
            .any(|p| m.starts_with(p))
    })
}

/// A locally administered MAC: the second bit of its first octet set, as a
/// randomised client MAC's is.
pub fn locally_administered(m: &str) -> bool {
    mac(m)
        .and_then(|m| u8::from_str_radix(&m[..2], 16).ok())
        .is_some_and(|b| b & 0x02 != 0)
}

/// Each node's distance over the links from the spanning-tree root —
/// the switch whose own MAC the rows name as root — or, where no row names
/// one, from the collected routers and firewalls.
fn depths(devices: &[&DeviceIn], graph: &Graph, ids: &Identities) -> BTreeMap<String, usize> {
    let mut roots: BTreeSet<String> = BTreeSet::new();
    for d in devices {
        for r in d.rows("stp") {
            if let Some(n) = r
                .get("root_bridge")
                .and_then(mac)
                .and_then(|m| ids.by_mac(&m))
            {
                roots.insert(n.clone());
            }
        }
    }
    if roots.is_empty() {
        roots = graph
            .nodes
            .iter()
            .filter(|n| {
                n.kind == NodeKind::Collected
                    && matches!(n.role.as_deref(), Some("router") | Some("firewall"))
            })
            .map(|n| n.id.clone())
            .collect();
    }
    let mut out: BTreeMap<String, usize> = roots.iter().map(|r| (r.clone(), 0)).collect();
    let mut queue: std::collections::VecDeque<String> = roots.into_iter().collect();
    while let Some(n) = queue.pop_front() {
        let d = out[&n];
        for l in &graph.links {
            let next = if l.a.node == n {
                &l.b.node
            } else if l.b.node == n {
                &l.a.node
            } else {
                continue;
            };
            if !out.contains_key(next) {
                out.insert(next.clone(), d + 1);
                queue.push_back(next.clone());
            }
        }
    }
    out
}

/// A wireless controller's clients, each on the access point it is
/// associated with. A wired placement of the same MAC is where the
/// controller's uplink learned it, not where the client is, and gives way.
fn wireless_clients(
    devices: &[&DeviceIn],
    graph: &mut Graph,
    ids: &Identities,
    ip_of: &BTreeMap<String, String>,
) {
    for d in devices {
        for r in d
            .rows("endpoint")
            .iter()
            .filter(|r| r.get("seen_via") == Some("wireless"))
        {
            let (Some(m), Some(ap)) = (r.get("mac").and_then(mac), r.get("switch")) else {
                continue;
            };
            let Some(node) = ids.find(None, None, Some(ap), None).or_else(|| {
                graph
                    .nodes
                    .iter()
                    .find(|n| n.name == ap)
                    .map(|n| n.id.clone())
            }) else {
                continue;
            };
            graph.endpoints.retain(|e| e.mac != m);
            graph.unplaced.retain(|u| u.mac != m);
            let ip = r
                .get("ip")
                .map(str::to_string)
                .or_else(|| ip_of.get(&m).cloned());
            let randomized = locally_administered(&m);
            graph.endpoints.push(Endpoint {
                switch: node,
                port: r.get("port").unwrap_or("wireless").to_string(),
                mac: m,
                ip,
                vlan: r.get("vlan").map(str::to_string),
                randomized,
                source: Sighting::Wireless,
                access_point: None,
            });
        }
    }
}

/// What a router's or firewall's ARP table knows and no switch learned —
/// the hosts of a Wi-Fi or IoT network behind a FortiGate — hangs off the
/// interface the router knows it on. A host a switch placed on a port of
/// its own or behind a neighbour stays there, one a switch learned only in
/// transit is unplaced, and a known box is not an endpoint. Nor is a
/// gateway: a virtual router's MAC is whichever router is active, the
/// next hop of one of the box's own routes is the router it sends to, and
/// any other address under that router's MAC is the router again or a
/// host beyond it.
fn behind_routers(
    devices: &[&DeviceIn],
    graph: &mut Graph,
    ids: &Identities,
    wireless: &BTreeMap<String, Option<String>>,
) {
    let mut placed: BTreeSet<String> = graph
        .endpoints
        .iter()
        .map(|e| e.mac.clone())
        .chain(graph.unplaced.iter().map(|u| u.mac.clone()))
        .collect();
    for d in devices {
        if !matches!(d.role.as_deref(), Some("firewall") | Some("router")) {
            continue;
        }
        let Some(node) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        let next_hops: BTreeSet<String> = graph
            .node(&node)
            .into_iter()
            .flat_map(|n| n.routes.iter())
            .flat_map(|r| r.next_hops.iter().cloned())
            .collect();
        // The MACs that answer for an address this box sends traffic on
        // to: routers. Whatever other address is listed under one is the
        // same router's, or a host beyond it, and no host here.
        let routers: BTreeSet<String> = d
            .rows("arp")
            .iter()
            .filter(|r| r.get("ip").is_some_and(|ip| next_hops.contains(ip.trim())))
            .filter_map(|r| r.get("mac").and_then(mac))
            .collect();
        for r in d.rows("arp") {
            let (Some(m), Some(iface)) = (r.get("mac").and_then(mac), r.get("interface")) else {
                continue;
            };
            // A box the graph knows by MAC or by this address is not an endpoint.
            if ids.by_mac(&m).is_some()
                || crate::identity::never_identifies(&m)
                || routers.contains(&m)
                || r.get("ip").is_some_and(|ip| {
                    ids.by_ip(ip.trim()).is_some() || next_hops.contains(ip.trim())
                })
                || !placed.insert(m.clone())
            {
                continue;
            }
            let randomized = locally_administered(&m);
            let source = by_arp(wireless, &m);
            graph.endpoints.push(Endpoint {
                switch: node.clone(),
                port: iface.to_string(),
                mac: m,
                ip: r.get("ip").map(str::to_string),
                vlan: None,
                randomized,
                source,
                access_point: None,
            });
        }
    }
}

/// A row of a device's own list of hosts that names a place of its own
/// kind: a wireless controller's client on its access point, which
/// `wireless_clients` places there.
fn on_a_controllers_access_point(r: &Row) -> bool {
    r.get("seen_via") == Some("wireless")
}

/// The hosts a firewall or router knows only from its own lists (its
/// leases, the devices it has identified) and no table has: each on the
/// interface the list has it on, or the wireless network where the list
/// names no interface, as a crawl lists them. A row that names neither
/// says a device exists and not where, and places nothing. Never a MAC an
/// ARP table or a forwarding table has, which those placed or left out by
/// rules of their own; never a virtual router's MAC; never a box the graph
/// knows by its MAC, by the row's address or by the name the list gives
/// it, the device itself among them.
fn listed_hosts(
    devices: &[&DeviceIn],
    graph: &mut Graph,
    ids: &Identities,
    wireless: &BTreeMap<String, Option<String>>,
    ip_of: &BTreeMap<String, String>,
) {
    let mut seen: BTreeSet<String> = graph
        .endpoints
        .iter()
        .map(|e| e.mac.clone())
        .chain(graph.unplaced.iter().map(|u| u.mac.clone()))
        .collect();
    for d in devices {
        seen.extend(
            d.rows("arp")
                .iter()
                .chain(d.rows("mac_table"))
                .filter_map(|r| r.get("mac").and_then(mac)),
        );
    }
    for d in devices {
        if !matches!(d.role.as_deref(), Some("firewall") | Some("router")) {
            continue;
        }
        let Some(node) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        // The name the device's lists give each MAC.
        let named: BTreeMap<String, &str> = d
            .rows("endpoint_profile")
            .iter()
            .filter_map(|r| Some((r.get("mac").and_then(mac)?, r.get("host_name")?)))
            .collect();
        for r in d
            .rows("endpoint")
            .iter()
            .filter(|r| !on_a_controllers_access_point(r))
        {
            let Some(m) = r.get("mac").and_then(mac) else {
                continue;
            };
            let ip = r.get("ip").map(str::trim).filter(|ip| !ip.is_empty());
            let network = wireless.get(&m).cloned().flatten();
            let Some(place) = r
                .get("port")
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(str::to_string)
                .or(network)
            else {
                continue;
            };
            if seen.contains(&m)
                || crate::identity::never_identifies(&m)
                || ids.by_mac(&m).is_some()
                || ip.is_some_and(|ip| ids.by_ip(ip).is_some())
                || named
                    .get(&m)
                    .is_some_and(|name| ids.find(None, None, Some(name), None).is_some())
            {
                continue;
            }
            seen.insert(m.clone());
            let randomized = locally_administered(&m);
            let source = if wireless.contains_key(&m) {
                Sighting::Wireless
            } else {
                Sighting::DeviceList
            };
            graph.endpoints.push(Endpoint {
                switch: node.clone(),
                port: place,
                ip: ip.map(str::to_string).or_else(|| ip_of.get(&m).cloned()),
                mac: m,
                vlan: None,
                randomized,
                source,
                access_point: None,
            });
        }
    }
}

/// The access point each wireless client is on, where a row of a
/// controller's list says: the access point it names, or the one whose
/// serial a lease gives, as the node the controller's own list of access
/// points made of it. A client placed on the access point itself says it
/// by where it is; a name or serial no node carries says nothing.
fn on_access_points(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    let mut ap_of: BTreeMap<String, String> = BTreeMap::new();
    for d in devices {
        for r in d
            .rows("endpoint")
            .iter()
            .filter(|r| !on_a_controllers_access_point(r))
        {
            let Some(m) = r.get("mac").and_then(mac) else {
                continue;
            };
            let said = |k: &str| {
                r.extra
                    .get(k)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
            };
            // The name a list gives is stored as the row's `switch`.
            let name = said("ap_name").or(r.get("switch").map(str::trim));
            let serial = said("ap_serial");
            let found = name
                .and_then(|n| ids.find(None, None, Some(n), None))
                .or_else(|| {
                    [serial, name]
                        .into_iter()
                        .flatten()
                        .find_map(|s| ids.find(None, None, None, Some(s)))
                });
            if let Some(ap) = found {
                ap_of.entry(m).or_insert(ap);
            }
        }
    }
    for e in graph
        .endpoints
        .iter_mut()
        .filter(|e| e.source == Sighting::Wireless)
    {
        e.access_point = ap_of.get(&e.mac).filter(|ap| **ap != e.switch).cloned();
    }
}

fn name(graph: &Graph, id: &str) -> String {
    graph
        .node(id)
        .map(|n| n.name.clone())
        .unwrap_or_else(|| id.to_string())
}
