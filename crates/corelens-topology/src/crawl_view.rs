//! The graph as the review screen already reads it (the approved choice for
//! Build in Rust, feed the existing review and diagram code). A
//! collected node is a `CrawledDevice` whose `neighbors` are its CDP/LLDP
//! links (a bundle's members each, with the bundle in `port_channels`, which
//! is how the page folds a LAG), whose `attached` are the devices and
//! endpoints placed on its ports by MAC (which is how the page draws what is
//! inferred, and how it finds a crowd behind a port), and whose `stack` holds
//! its members. A neighbour nobody collected is in `not_visited`. What a
//! device administers with no port named is in its `details.managed`, a
//! relation and not a neighbour, and the provider's router its default
//! route leaves by is a neighbour found by `DefaultRoute` and listed in
//! `not_visited`: both as a crawl hands them over, so the page reads the
//! two alike. Each attached sighting says what kind of place its port
//! names by the table that placed it (a forwarding table's socket, an ARP
//! table's interface, a wireless network), and a neighbour given an
//! address from a table says which kind of table. The types are the
//! crawl's own, so the stored run is exactly what a crawl stores. A
//! collected device's `details` carry its spanning tree, port states, VLAN
//! modes, VLANs, error counters and uptime as a crawl's do (`crate::details`), so the
//! findings, the roles and the inventory read both engines alike.

use std::collections::{BTreeMap, BTreeSet};

use corelens_discover::crawl::{AttachedDevice, CrawledDevice, DeviceDetails, PortKind, ReachedBy};
use corelens_discover::defaultroute::DefaultNextHop;
use corelens_discover::etherchannel::PortChannel;
use corelens_discover::routes::Route;
use corelens_discover::stacking::{StackInfo, StackKind, StackMember};
use corelens_discover::types::{DeviceAddress, DeviceClass, Neighbor, Protocol};

use crate::ifname::short;
use crate::model::*;

pub struct CrawlView {
    pub devices: Vec<CrawledDevice>,
    pub not_visited: Vec<Neighbor>,
}

/// The review toggles (the approved P2 plan): what goes to the page.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ViewOptions {
    /// A bundle's cables folded into one link (the page folds on `port_channels`).
    pub collapse_bundles: bool,
    /// A stack drawn as one node with its members; off, as the box it was reached on.
    pub collapse_stacks: bool,
    /// Neighbours nobody collected, and unknown switches' crowds.
    pub placeholders: bool,
    /// Links below this are left out: 1.0 seen from both ends, 0.7 one end, 0.6 by MAC.
    pub min_confidence: f32,
    /// Only endpoints and MAC placements in this VLAN.
    pub vlan: Option<String>,
    /// Only this VRF's routes (`default` for the global table).
    pub vrf: Option<String>,
    /// The run's seeds (addresses or names), where hop 0 is. Empty,
    /// the first collected device is the seed.
    pub seeds: Vec<String>,
}

impl Default for ViewOptions {
    fn default() -> Self {
        ViewOptions {
            collapse_bundles: true,
            collapse_stacks: true,
            placeholders: true,
            min_confidence: 0.0,
            vlan: None,
            vrf: None,
            seeds: Vec::new(),
        }
    }
}

/// Each node's distance from the seeds over the graph's links, which
/// is the row the page draws it on. A node no link reaches sits one past the
/// furthest reached.
fn hops_from_seeds(graph: &Graph, seeds: &[String]) -> BTreeMap<String, usize> {
    let is_seed = |n: &Node| {
        seeds.iter().any(|s| {
            let s = s.trim();
            n.mgmt_ip.as_deref() == Some(s)
                || n.addresses.iter().any(|(ip, _, _, _)| ip == s)
                || n.device_ids.iter().any(|d| d == s)
                || n.name.eq_ignore_ascii_case(s)
        })
    };
    let mut adjacent: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for l in &graph.links {
        adjacent
            .entry(l.a.node.as_str())
            .or_default()
            .push(l.b.node.as_str());
        adjacent
            .entry(l.b.node.as_str())
            .or_default()
            .push(l.a.node.as_str());
    }
    let mut starts: Vec<&str> = graph
        .nodes
        .iter()
        .filter(|n| is_seed(n))
        .map(|n| n.id.as_str())
        .collect();
    if starts.is_empty() {
        // No seed named: the best-connected collected device is the middle
        // of the picture, by its cables. The way out is not one of them.
        let cables = |id: &str| {
            graph
                .links
                .iter()
                .filter(|l| l.kind.is_cable())
                .filter(|l| l.a.node == id || l.b.node == id)
                .count()
        };
        starts.extend(
            graph
                .nodes
                .iter()
                .filter(|n| n.kind == NodeKind::Collected)
                .max_by_key(|n| cables(&n.id))
                .map(|n| n.id.as_str()),
        );
    }
    let mut hops: BTreeMap<String, usize> = BTreeMap::new();
    let mut queue: std::collections::VecDeque<(&str, usize)> =
        starts.iter().map(|s| (*s, 0)).collect();
    while let Some((id, h)) = queue.pop_front() {
        if hops.contains_key(id) {
            continue;
        }
        hops.insert(id.to_string(), h);
        for next in adjacent.get(id).into_iter().flatten() {
            if !hops.contains_key(*next) {
                queue.push_back((next, h + 1));
            }
        }
    }
    let unreached = if hops.is_empty() {
        0
    } else {
        hops.values().copied().max().unwrap_or(0) + 1
    };
    for n in &graph.nodes {
        hops.entry(n.id.clone()).or_insert(unreached);
    }
    hops
}

/// What a device of a catalog's role is drawn as; `None` for a role that
/// names no kind of device.
pub fn class_of_role(role: &str) -> Option<DeviceClass> {
    Some(match role {
        "switch" | "access_switch" | "l3_switch" => DeviceClass::Switch,
        "router" => DeviceClass::Router,
        "firewall" => DeviceClass::Firewall,
        "wlc" => DeviceClass::WirelessController,
        "ap" => DeviceClass::AccessPoint,
        "host" => DeviceClass::Server,
        _ => return None,
    })
}

pub fn class_of(node: &Node) -> DeviceClass {
    node.role
        .as_deref()
        .and_then(class_of_role)
        .unwrap_or_else(|| {
            corelens_discover::classify::classify(
                node.platform.as_deref(),
                &node.capabilities,
                node.version.as_deref(),
            )
        })
}

/// The model a node is shown with, or nothing. A collected device's is what
/// its own tables name. One nobody logged in to is known by what a
/// neighbour heard, which is its whole description, version text and
/// copyright and all: only the model those words name is shown.
fn shown_platform(node: &Node) -> Option<String> {
    let said = node.model.as_deref().or(node.platform.as_deref())?;
    if node.kind == NodeKind::Collected {
        return Some(said.to_string());
    }
    corelens_discover::model::model_named(said)
}

fn addresses_of(node: &Node) -> Vec<DeviceAddress> {
    let mut out: Vec<DeviceAddress> = Vec::new();
    if let Some(ip) = &node.mgmt_ip {
        out.push(DeviceAddress {
            ip: ip.clone(),
            interface: None,
            is_management: true,
        });
    }
    for (ip, iface, _, mgmt) in &node.addresses {
        if out.iter().any(|a| &a.ip == ip) {
            continue;
        }
        out.push(DeviceAddress {
            ip: ip.clone(),
            interface: iface.clone(),
            is_management: *mgmt,
        });
    }
    out
}

// A subnet that joins exactly two interfaces.
use crate::l3::is_point_to_point;

fn protocol_of(kind: LinkKind) -> Protocol {
    match kind {
        LinkKind::Cdp => Protocol::Cdp,
        LinkKind::Api => Protocol::Controller,
        LinkKind::Description => Protocol::Description,
        LinkKind::Manual => Protocol::Manual,
        LinkKind::DefaultRoute => Protocol::DefaultRoute,
        _ => Protocol::Lldp,
    }
}

/// What kind of place a sighting's port names, from the table that placed it.
fn port_kind_of(source: Sighting) -> PortKind {
    match source {
        Sighting::MacTable => PortKind::SwitchPort,
        Sighting::Arp => PortKind::L3Interface,
        Sighting::Wireless => PortKind::Ssid,
        // A firewall's list has a host on the interface whose network
        // it is in, as its ARP table would.
        Sighting::DeviceList => PortKind::L3Interface,
    }
}

/// `from_table`: the node advertised no address and a table of that kind
/// gave its addresses; the first is the one chosen, the rest are kept
/// beside it.
fn neighbor_record(
    other: &Node,
    local: Option<String>,
    remote: Option<String>,
    kind: LinkKind,
    from_table: Option<AddressSource>,
) -> Neighbor {
    Neighbor {
        device_id: other.name.clone(),
        short_name: other.name.clone(),
        addresses: addresses_of(other)
            .into_iter()
            .take(if from_table.is_some() { usize::MAX } else { 1 })
            // The way out is known by the address a route names, which
            // nobody reached it on: no management address, as a crawl
            // hands it over.
            .map(|a| DeviceAddress {
                is_management: a.is_management && other.kind != NodeKind::WayOut,
                ..a
            })
            .collect(),
        local_interface: local,
        remote_interface: remote,
        platform: shown_platform(other),
        capabilities: other.capabilities.clone(),
        version: other.version.clone(),
        class: class_of(other),
        discovered_by: protocol_of(kind),
        serial: other.serials.iter().next().cloned(),
        chassis_id: other.macs.iter().next().cloned(),
        peer_mac: None,
        address_source: from_table.map(|t| t.as_str().to_string()),
        // The way out is known by an address and the MAC ARP has for it:
        // the maker that MAC's prefix is registered to is all else there is.
        vendor: (other.kind == NodeKind::WayOut)
            .then(|| other.macs.iter().next())
            .flatten()
            .and_then(|m| corelens_discover::oui::vendor(m))
            .map(str::to_string),
    }
}

/// The protocol a managed relation is handed over under.
fn relation_protocol(m: &Managed) -> Protocol {
    if m.kind == "fortilink" {
        Protocol::FortiLink
    } else {
        Protocol::Controller
    }
}

/// Which way is out: the next hop of the IPv4 default route of the global
/// table, or of a firewall's virtual domain or context,
/// of several the one with the lowest administrative distance and then the
/// lowest metric, and of its next hops the first, as a crawl reads it. A
/// default route out of an interface with no next hop says no address. A
/// switch that does not route has the default gateway it is set with.
fn default_next_hop(node: &Node, own: &crate::details::NodeDetails) -> Option<String> {
    node.routes
        .iter()
        .filter(|r| r.is_way_out() && !r.next_hops.is_empty())
        .min_by_key(|r| (r.ad.unwrap_or(u32::MAX), r.metric.unwrap_or(u32::MAX)))
        .and_then(|r| r.next_hops.first().cloned())
        .or_else(|| own.default_gateway.clone())
}

/// Every next hop of the global table's IPv4 default route, each with the
/// interface its route leaves by where the route has that one next hop:
/// the device's one default next hop first, then the rest in the order of
/// their routes' administrative distance and metric, each address once.
/// The list a crawl keeps, made by the crawl's own rule.
fn default_next_hops(node: &Node, own: &crate::details::NodeDetails) -> Vec<DefaultNextHop> {
    let mut routes: Vec<&NodeRoute> = node.routes.iter().filter(|r| r.is_way_out()).collect();
    routes.sort_by_key(|r| (r.ad.unwrap_or(u32::MAX), r.metric.unwrap_or(u32::MAX)));
    let said = routes
        .iter()
        .flat_map(|r| {
            r.next_hops.iter().map(|hop| DefaultNextHop {
                address: hop.trim().to_string(),
                interface: r.interface.clone().filter(|_| r.next_hops.len() == 1),
            })
        })
        .collect();
    corelens_discover::defaultroute::all_next_hops(
        default_next_hop(node, own).as_deref(),
        said,
        Vec::new(),
        &[],
    )
}

/// A routing protocol in the crawl's word for it, however the device
/// writes it: by a letter, by a name, by the kind of route it learned
/// (Comware's `O_ASE2`), or with the process's name (NX-OS's
/// `ospf-UNDERLAY`). One nothing here knows is kept as it came.
fn protocol_word(printed: &str) -> String {
    let printed = printed.trim_end_matches('*').trim();
    let lower = printed.to_ascii_lowercase();
    let known = match printed {
        "C" | "L" => "connected",
        "S" => "static",
        "O" | "IA" | "E1" | "E2" | "N1" | "N2" => "ospf",
        "B" => "bgp",
        "D" | "EX" => "eigrp",
        "R" => "rip",
        "i" | "L1" | "L2" => "isis",
        _ => {
            // `local, direct` is one route of two words.
            let first = lower.split([',', ' ']).next().unwrap_or_default();
            let word = first.split_once('-').map_or(first, |(p, _)| p);
            match word {
                "connected" | "direct" | "local" => "connected",
                "static" => "static",
                "ospf" | "ospfv3" => "ospf",
                w if w.starts_with("o_") => "ospf",
                "bgp" | "ibgp" | "ebgp" => "bgp",
                "eigrp" => "eigrp",
                "rip" | "ripng" => "rip",
                "isis" | "is" => "isis",
                _ => return printed.to_string(),
            }
        }
    };
    known.to_string()
}

/// The routing table in the crawl's form; VRF tables apart, as the crawl keeps them.
fn details_of(node: &Node, vrf: Option<&str>) -> DeviceDetails {
    let mut details = DeviceDetails::default();
    for r in &node.routes {
        if let Some(want) = vrf {
            if r.vrf.as_deref().unwrap_or("default") != want {
                continue;
            }
        }
        let protocol = protocol_word(&r.proto);
        let route = Route {
            family: if r.prefix.contains(':') { 6 } else { 4 },
            prefix: r.prefix.clone(),
            code: r.proto.clone(),
            // Where some platforms print a next hop for a network the device
            // is on, it is the device's own address.
            next_hops: if protocol == "connected" {
                Vec::new()
            } else {
                r.next_hops.clone()
            },
            protocol,
            interface: r.interface.clone(),
            distance: r.ad,
            metric: r.metric,
            next_hop_vrf: None,
            segment_id: None,
        };
        match &r.vrf {
            Some(v) => details.vrf_routes.entry(v.clone()).or_default().push(route),
            None => details.routes.push(route),
        }
    }
    details
}

fn stack_of(node: &Node) -> Option<StackInfo> {
    if node.members.len() < 2 {
        return None;
    }
    let kind = match (node.stack_kind.as_deref(), node.os.as_deref()) {
        (Some("svl"), _) => StackKind::StackWiseVirtual,
        (Some("vsf"), _) => StackKind::Vsf,
        (Some("virtual_chassis"), _) => StackKind::VirtualChassis,
        (_, Some("aoss")) => StackKind::ArubaStack,
        (_, Some("cisco_ios")) => StackKind::StackWise,
        _ => StackKind::VendorStack,
    };
    Some(StackInfo {
        kind,
        members: node
            .members
            .iter()
            .map(|m| StackMember {
                id: m.id.clone(),
                role: m.role.clone(),
                state: None,
                model: m.model.clone(),
                serial: m.serial.clone(),
                mac: m.mac.clone(),
                priority: None,
            })
            .collect(),
        peer: None,
        inter_switch_link: None,
        peer_reachable: None,
        unverified: false,
    })
}

/// The HA cluster or vPC/MLAG/VSX pair `node` is one of, with the other
/// boxes named; none for a stack, which is drawn as one node.
fn ha_of(
    graph: &Graph,
    node: &Node,
    by_id: &BTreeMap<&str, &Node>,
) -> Option<corelens_discover::crawl::HaMembership> {
    let g = graph.groups.iter().find(|g| {
        matches!(g.kind, GroupKind::HaCluster | GroupKind::Mlag) && g.nodes.contains(&node.id)
    })?;
    let shown = |n: &Node| {
        let twin = graph
            .nodes
            .iter()
            .filter(|o| o.name.eq_ignore_ascii_case(&n.name))
            .count()
            > 1;
        match n.serials.iter().next() {
            Some(s) if twin => format!("{} ({s})", n.name),
            _ => n.name.clone(),
        }
    };
    let mut peers: Vec<String> = g
        .nodes
        .iter()
        .filter(|id| **id != node.id)
        .filter_map(|id| by_id.get(id.as_str()))
        .map(|n| shown(n))
        .collect();
    // A pair whose peer was not collected: its note, an address or a name.
    if peers.is_empty() {
        if let Some((_, peer)) = node.pair.as_ref().filter(|(_, p)| !p.is_empty()) {
            peers.push(
                by_id
                    .get(peer.as_str())
                    .map(|n| shown(n))
                    .unwrap_or_else(|| peer.clone()),
            );
        }
    }
    if peers.is_empty() && g.kind == GroupKind::HaCluster {
        peers = g
            .members
            .iter()
            .filter(|s| !node.serials.contains(&s.to_ascii_uppercase()))
            // A cluster known by addresses: the node's own is not its peer.
            .filter(|s| {
                node.mgmt_ip.as_deref() != Some(s.as_str())
                    && !node.addresses.iter().any(|a| &a.0 == *s)
            })
            .cloned()
            .collect();
    }
    Some(corelens_discover::crawl::HaMembership {
        kind: match g.kind {
            GroupKind::HaCluster => "ha_cluster".into(),
            _ => "mlag".into(),
        },
        name: g.name.clone(),
        peers,
    })
}

pub fn view(graph: &Graph) -> CrawlView {
    view_with(graph, &ViewOptions::default())
}

pub fn view_with(graph: &Graph, opts: &ViewOptions) -> CrawlView {
    let by_id: BTreeMap<&str, &Node> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    // How many things each switch port has behind it, for the page's crowd
    // rule. Only what a forwarding table placed: the hosts an ARP table
    // has on an interface, or a wireless network's clients, are the size
    // of a network and no sign of a switch behind a port.
    let mut population: BTreeMap<(String, String), usize> = BTreeMap::new();
    for e in graph
        .endpoints
        .iter()
        .filter(|e| e.source == Sighting::MacTable)
    {
        *population
            .entry((e.switch.clone(), e.port.clone()))
            .or_default() += 1;
    }
    let hops = hops_from_seeds(graph, &opts.seeds);
    let from_table = |id: &str| graph.arp_addresses.get(id).map(|a| a.source);
    // A device nobody logged into but whose cable to another
    // uncollected device the graph holds — a controller's AP and the switch
    // it reports hanging off — is drawn as a device of its own,
    // marked reported rather than reached, so the cable is on the page; so
    // is one with hosts placed behind it. A collected device's own
    // neighbours draw every other placeholder.
    let kind_of = |id: &str| by_id.get(id).map(|n| n.kind);
    let promoted: BTreeSet<&str> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Neighbor && opts.placeholders)
        .filter(|n| {
            graph.endpoints.iter().any(|e| e.switch == n.id)
                || graph.links.iter().any(|l| {
                    (l.a.node == n.id && kind_of(&l.b.node) == Some(NodeKind::Neighbor))
                        || (l.b.node == n.id && kind_of(&l.a.node) == Some(NodeKind::Neighbor))
                })
        })
        .map(|n| n.id.as_str())
        .collect();
    let mut devices = Vec::new();
    for node in graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Collected || promoted.contains(n.id.as_str()))
    {
        let mut neighbors = Vec::new();
        let mut attached = Vec::new();
        let mut port_channels: Vec<PortChannel> = Vec::new();
        for l in &graph.links {
            let (me, other) = if l.a.node == node.id {
                (&l.a, &l.b)
            } else if l.b.node == node.id {
                (&l.b, &l.a)
            } else {
                continue;
            };
            let Some(other_node) = by_id.get(other.node.as_str()) else {
                continue;
            };
            if l.confidence < opts.min_confidence {
                continue;
            }
            if !opts.placeholders && other_node.kind != NodeKind::Collected {
                continue;
            }
            if l.kind == LinkKind::InferredMac {
                // Only the side whose table learned the MAC carries it,
                // which is the link's first end: the box found there does
                // not list its finder as a host on its own port. An unknown
                // switch is drawn by the page from the crowd of endpoints
                // on that port.
                if l.a.node != node.id
                    || me.port.is_none()
                    || other_node.kind == NodeKind::UnknownSwitch
                {
                    continue;
                }
                attached.push(AttachedDevice {
                    mac: other_node.macs.iter().next().cloned().unwrap_or_default(),
                    port: short(me.port.as_deref().unwrap_or("")),
                    address: other_node.mgmt_ip.clone(),
                    vendor: None,
                    hostname: Some(other_node.name.clone()),
                    class: Some(class_of(other_node)),
                    port_population: 1,
                    vlan: None,
                    // One box on the far end of this port: a socket,
                    // whichever table gave the box away.
                    port_kind: PortKind::SwitchPort,
                    access_point: None,
                });
                continue;
            }
            match &l.bundle {
                Some(b) => {
                    let mine_first = l.a.node == node.id;
                    let name = if mine_first {
                        b.a_name.clone()
                    } else {
                        b.b_name.clone()
                    };
                    let mut my_members = Vec::new();
                    for (x, y) in &b.members {
                        let (mp, op) = if mine_first { (x, y) } else { (y, x) };
                        my_members.push(short(mp));
                        neighbors.push(neighbor_record(
                            other_node,
                            Some(short(mp)).filter(|s| !s.is_empty()),
                            Some(short(op)).filter(|s| !s.is_empty()),
                            l.kind,
                            from_table(&other_node.id),
                        ));
                    }
                    if let (Some(n), true) = (name, opts.collapse_bundles) {
                        port_channels.push(PortChannel {
                            name: short(&n),
                            protocol: "-".into(),
                            members: my_members,
                        });
                    }
                }
                None => neighbors.push(neighbor_record(
                    other_node,
                    me.port.as_deref().map(short),
                    other.port.as_deref().map(short),
                    l.kind,
                    from_table(&other_node.id),
                )),
            }
        }
        // A /30, /31 or /127 both ends of which were collected is a
        // cable, whether or not CDP or LLDP said so; drawn unless a link
        // between the two is already drawn.
        for adj in graph.l3.iter().filter(|a| is_point_to_point(&a.subnet)) {
            let (mine, theirs, their_id) = if adj.a == node.id {
                (&adj.a_if, &adj.b_if, &adj.b)
            } else if adj.b == node.id {
                (&adj.b_if, &adj.a_if, &adj.a)
            } else {
                continue;
            };
            let Some(other_node) = by_id.get(their_id.as_str()) else {
                continue;
            };
            let cabled = graph.links.iter().any(|l| {
                (l.a.node == adj.a && l.b.node == adj.b) || (l.a.node == adj.b && l.b.node == adj.a)
            });
            // Nor is it one where neither end is a port.
            let on_vlans = corelens_discover::p2p::is_vlan_interface(mine.as_deref())
                && corelens_discover::p2p::is_vlan_interface(theirs.as_deref());
            if cabled
                || on_vlans
                || neighbors
                    .iter()
                    .any(|n: &Neighbor| n.short_name == other_node.name)
            {
                continue;
            }
            let mut n = neighbor_record(
                other_node,
                mine.as_deref().map(short),
                theirs.as_deref().map(short),
                LinkKind::Lldp,
                from_table(&other_node.id),
            );
            n.discovered_by = Protocol::Subnet;
            neighbors.push(n);
        }
        // How many share a sighting's switch port; none where it names an
        // interface or a wireless network, which is no port to count on.
        let sharing = |e: &Endpoint| {
            if e.source != Sighting::MacTable {
                return 0;
            }
            population
                .get(&(e.switch.clone(), e.port.clone()))
                .copied()
                .unwrap_or(1)
        };
        let crowd = |e: &Endpoint| sharing(e) >= crate::inferred::CROWD;
        for e in graph.endpoints.iter().filter(|e| e.switch == node.id) {
            if opts.min_confidence > 0.6 || (!opts.placeholders && crowd(e)) {
                continue;
            }
            if let Some(v) = &opts.vlan {
                if e.vlan.as_deref() != Some(v.as_str()) {
                    continue;
                }
            }
            attached.push(AttachedDevice {
                mac: e.mac.clone(),
                // A wireless network's name is no interface name to shorten.
                port: if e.source == Sighting::Wireless {
                    e.port.clone()
                } else {
                    short(&e.port)
                },
                address: e.ip.clone(),
                // The maker, from the MAC's registered prefix, as the classic crawl lists it.
                vendor: corelens_discover::oui::vendor(&e.mac).map(str::to_string),
                hostname: None,
                class: None,
                port_population: sharing(e),
                vlan: e.vlan.clone(),
                // By the table that placed it, whatever the device is: a
                // router's switch port is a socket and a layer-3 switch's
                // VLAN interface is a network.
                port_kind: port_kind_of(e.source),
                // By the name the access point's own node carries.
                access_point: e
                    .access_point
                    .as_deref()
                    .and_then(|id| by_id.get(id))
                    .map(|n| n.name.clone()),
            });
        }
        // What this device administers and names no port of: a relation,
        // kept apart from its cables. A managed switch or access point is
        // listed whatever else hears it and whether or not a cable to it
        // is known: the cable is drawn from whoever reports it, and the
        // relation is never one.
        let managed: Vec<Neighbor> = graph
            .managed
            .iter()
            .filter(|m| m.controller == node.id)
            .filter_map(|m| {
                let other = by_id.get(m.node.as_str())?;
                if !opts.placeholders && other.kind != NodeKind::Collected {
                    return None;
                }
                let mut n =
                    neighbor_record(other, None, None, LinkKind::Api, from_table(&other.id));
                n.discovered_by = relation_protocol(m);
                Some(n)
            })
            .collect();
        let addresses = addresses_of(node);
        let address = addresses.first().map(|a| a.ip.clone()).unwrap_or_default();
        // What the device's own tables say of its ports: nothing for a
        // device nobody logged into.
        let own = graph.details.get(&node.id).cloned().unwrap_or_default();
        devices.push(CrawledDevice {
            hostname: node.name.clone(),
            address: address.clone(),
            addresses,
            probe_target: address,
            class: class_of(node),
            platform: shown_platform(node),
            serial: node.serials.iter().next().cloned(),
            version: node.version.clone(),
            neighbors,
            hops: hops.get(&node.id).copied().unwrap_or(0),
            reached_by: if node.kind == NodeKind::Collected {
                ReachedBy::Ssh
            } else {
                ReachedBy::Reported
            },
            attached,
            port_channels,
            default_next_hop: default_next_hop(node, &own),
            stack: if opts.collapse_stacks {
                stack_of(node)
            } else {
                None
            },
            details: corelens_discover::crawl::DeviceDetails {
                tunnels: graph
                    .overlays
                    .iter()
                    .filter(|o| o.a == node.id)
                    .map(|o| corelens_discover::overlay::Tunnel {
                        kind: o.kind.clone(),
                        name: o.name.clone(),
                        local: o.local_ip.clone(),
                        remote: o.remote_ip.clone(),
                        peer: o
                            .b
                            .as_deref()
                            .and_then(|b| by_id.get(b))
                            .map(|n| n.name.clone()),
                    })
                    .collect(),
                ha: ha_of(graph, node, &by_id),
                managed,
                default_next_hops: default_next_hops(node, &own),
                names_no_neighbour: node.kind == NodeKind::Collected
                    && !graph.names_neighbours(node),
                spanning_tree: own.spanning_tree,
                spanning_tree_off: own.spanning_tree_off,
                vlans: own.vlans,
                port_vlans: own.port_vlans,
                ports: own.ports,
                uptime_seconds: own.uptime_seconds,
                counters: own.counters,
                virtual_addresses: own.virtual_addresses,
                ..details_of(node, opts.vrf.as_deref())
            },
            dns_name: None,
            location: None,
            evidence: Default::default(),
        });
    }
    let not_visited = graph
        .nodes
        .iter()
        .filter(|n| {
            opts.placeholders
                && ((n.kind == NodeKind::Neighbor && !promoted.contains(n.id.as_str()))
                    || n.kind == NodeKind::WayOut)
        })
        .map(|n| {
            let found = graph
                .links
                .iter()
                .find(|l| l.a.node == n.id || l.b.node == n.id);
            let link = found.map(|l| l.kind);
            // The way out is listed as the device whose route names it
            // has it: on the interface it leaves by, as a crawl lists it.
            let leaves_by = found
                .filter(|l| l.kind == LinkKind::DefaultRoute && l.b.node == n.id)
                .and_then(|l| l.a.port.as_deref())
                .map(short);
            let mut seen = neighbor_record(
                n,
                leaves_by,
                None,
                link.unwrap_or(LinkKind::Lldp),
                from_table(&n.id),
            );
            // Known by no cable: by the controller that manages it.
            if link.is_none() {
                if let Some(m) = graph.managed.iter().find(|m| m.node == n.id) {
                    seen.discovered_by = relation_protocol(m);
                }
            }
            seen
        })
        .collect();
    CrawlView {
        devices,
        not_visited,
    }
}
