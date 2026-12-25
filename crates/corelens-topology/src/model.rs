//! What the builder reads and what it writes.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

/// One row of one discovery table, as `collection_db::read_table` returns
/// it: the spec's columns, the command that produced it, and the rest.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub command: String,
    pub columns: BTreeMap<String, String>,
    pub extra: serde_json::Map<String, serde_json::Value>,
    /// When the reply this row came from arrived, in milliseconds since the
    /// epoch, where the collection kept it.
    pub at: Option<i64>,
}

impl Row {
    pub fn get(&self, column: &str) -> Option<&str> {
        self.columns
            .get(column)
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
    }
    /// A column's value split into items: a joined list (`a, b`) or a
    /// JSON array kept in `extra`.
    pub fn list(&self, column: &str) -> Vec<String> {
        self.get(column).map(split_list).unwrap_or_default()
    }
    /// The first item of a column that may hold a list: a port a table
    /// names with others beside it, whole where its name has a space in it
    /// (`Port 3`).
    pub fn first(&self, column: &str) -> Option<String> {
        self.list(column).into_iter().next()
    }
}

/// A joined list's items. Commas separate; a bare space separates only
/// when every piece on either side of it looks like an interface or an
/// address (has a digit, a slash or a dot), so `Gi1/0/1 Gi1/0/2` is two
/// and a Windows `Ethernet 2` or a `Port-channel 1` is one.
pub fn split_list(s: &str) -> Vec<String> {
    s.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .flat_map(|item| {
            let words: Vec<&str> = item.split_whitespace().collect();
            let looks_named = |w: &str| {
                w.chars()
                    .any(|c| c.is_ascii_digit() || c == '/' || c == '.' || c == ':')
            };
            if words.len() > 1 && words.iter().all(|w| looks_named(w)) {
                words.into_iter().map(str::to_string).collect::<Vec<_>>()
            } else {
                vec![words.join(" ")]
            }
        })
        .collect()
}

/// One device a collection reached, with its rows by table.
#[derive(Debug, Clone, Default)]
pub struct DeviceIn {
    pub device_id: String,
    /// The address the collection reached it on.
    pub host: String,
    pub os: Option<String>,
    pub role: Option<String>,
    pub prompt: String,
    pub version_text: String,
    pub tables: BTreeMap<String, Vec<Row>>,
}

impl DeviceIn {
    pub fn rows(&self, table: &str) -> &[Row] {
        self.tables.get(table).map(Vec::as_slice).unwrap_or(&[])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    /// Logged into by the collection.
    Collected,
    /// Named by a neighbour's CDP/LLDP but not collected.
    Neighbor,
    /// A port with many MACs and no neighbour: something unmanaged is there.
    UnknownSwitch,
    /// The next hop of a default route at a public address: the provider's
    /// router, the way out of the network. Known by its address alone,
    /// never collected, and no neighbour any protocol heard.
    WayOut,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Member {
    pub id: String,
    pub role: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub mac: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub kind: NodeKind,
    pub os: Option<String>,
    pub role: Option<String>,
    pub model: Option<String>,
    pub version: Option<String>,
    pub serials: BTreeSet<String>,
    pub macs: BTreeSet<String>,
    /// (ip, interface, prefix length, is management)
    pub addresses: Vec<(String, Option<String>, Option<u8>, bool)>,
    /// The address it was reached on, or advertised.
    pub mgmt_ip: Option<String>,
    /// Stack, VSS/SVL, VSF or virtual chassis: several boxes, one node.
    pub stack_kind: Option<String>,
    pub members: Vec<Member>,
    /// vPC, MLAG or VSX: two nodes that are one pair; the other one's id.
    pub pair: Option<(String, String)>,
    /// Which collected devices this node is (two collections of one box merge).
    pub device_ids: Vec<String>,
    pub platform: Option<String>,
    pub capabilities: Vec<String>,
    /// Its routing table, for the crawl view (Path-Trace reads the newest run).
    pub routes: Vec<NodeRoute>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NodeRoute {
    pub vrf: Option<String>,
    /// Read in a firewall's virtual domain or context, which is a firewall
    /// of its own: its table is named, and leads out of the network as a
    /// global one does. A VRF's is a customer's or a management port's.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub own_context: bool,
    pub prefix: String,
    pub proto: String,
    pub next_hops: Vec<String>,
    pub interface: Option<String>,
    pub ad: Option<u32>,
    pub metric: Option<u32>,
}

impl NodeRoute {
    /// The IPv4 default route of a table that leads out of the network.
    pub fn is_way_out(&self) -> bool {
        self.prefix == "0.0.0.0/0" && (self.vrf.is_none() || self.own_context)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Cdp,
    Lldp,
    /// A vendor's own statement: FortiLink, Meraki's topology.
    Api,
    /// A device's MAC learned on a switch port that has no neighbour on it.
    InferredMac,
    /// A port's spanning-tree designated bridge and port: another switch's.
    Stp,
    /// A bundle member's LACP partner: another switch's system and port.
    Lacp,
    /// An HA pair's heartbeat port: one member's sent bytes the other's received.
    Heartbeat,
    /// Two switches' forwarding tables: each learns the other, or the other's
    /// side, on the port, and no third switch lies between them.
    Fdb,
    /// An interface description that names the far device and port, read by
    /// a pattern the user gave; both were found among the collected devices.
    Description,
    /// Entered by hand. It replaces whatever discovery drew on its ports.
    Manual,
    /// A device's default route names the far end as its next hop: the way
    /// out, on the interface the device's own ARP table has it on.
    DefaultRoute,
}

impl LinkKind {
    /// Whether a link of this kind is a cable between its two ends: a
    /// thing plugged into a port, however it was learned. A default
    /// route's way out is not: it says where traffic leaves and by which
    /// interface, and nothing about what that interface is plugged into,
    /// so it takes no port, hides nothing learned on one, and is no hop of
    /// a layer-2 path. What a controller manages with no port named is not
    /// a link at all (`Graph::managed`).
    pub fn is_cable(self) -> bool {
        match self {
            LinkKind::Cdp
            | LinkKind::Lldp
            | LinkKind::Api
            | LinkKind::InferredMac
            | LinkKind::Stp
            | LinkKind::Lacp
            | LinkKind::Heartbeat
            | LinkKind::Fdb
            | LinkKind::Description
            | LinkKind::Manual => true,
            LinkKind::DefaultRoute => false,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Evidence {
    /// The collected device whose table said so.
    pub device: String,
    /// The command whose rows it was.
    pub command: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct End {
    pub node: String,
    /// The port in its long form, when anyone said which.
    pub port: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Bundle {
    pub a_name: Option<String>,
    pub b_name: Option<String>,
    /// (a port, b port) for each member cable.
    pub members: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Link {
    pub a: End,
    pub b: End,
    pub kind: LinkKind,
    /// 1.0 both ends said so · 0.7 one end · 0.6 MAC evidence · 0.4 shared subnet only.
    pub confidence: f32,
    /// Both ends reported the adjacency.
    pub both_directions: bool,
    pub bundle: Option<Bundle>,
    pub evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct L3Adjacency {
    pub a: String,
    pub a_if: Option<String>,
    pub b: String,
    pub b_if: Option<String>,
    pub vrf: Option<String>,
    pub subnet: String,
    /// Routing protocols that confirm it (a neighbour in the subnet).
    pub confirmed_by: Vec<String>,
    /// 0.4 on the shared subnet alone, 1.0 when a routing neighbour confirms it.
    pub confidence: f32,
}

/// One router's place on a shared subnet.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SegmentMember {
    pub node: String,
    pub iface: Option<String>,
    pub ip: String,
}

/// A subnet larger than a point-to-point one with three or more routers
/// on it: one segment they all join, rather than every pair of them.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct L3Segment {
    pub vrf: Option<String>,
    pub subnet: String,
    pub members: Vec<SegmentMember>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Overlay {
    pub a: String,
    pub b: Option<String>,
    pub kind: String,
    pub name: Option<String>,
    pub local_ip: Option<String>,
    pub remote_ip: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Finding {
    pub kind: String,
    pub note: String,
    pub nodes: Vec<String>,
}

/// The kind of table that gave a neighbour an address it did not
/// advertise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum AddressSource {
    /// An ARP table.
    Arp,
    /// A forwarding table that prints the address it saw each MAC use.
    MacTable,
}

impl AddressSource {
    /// The word the crawl result carries for it.
    pub fn as_str(self) -> &'static str {
        match self {
            AddressSource::Arp => "arp",
            AddressSource::MacTable => "mac_table",
        }
    }
}

/// The table row that gave a neighbour its address: the device whose
/// table it was, the command whose rows they were, what it said, and
/// which kind of table that is.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TableAddress {
    pub device: String,
    pub command: String,
    pub note: String,
    pub source: AddressSource,
}

/// A device another one administers, as the controller's own list says
/// it: a firewall's managed switch, a controller's access point. That it
/// exists and whose it is are certain; where it is plugged in is not
/// said, so it is a relation and no cable.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Managed {
    pub controller: String,
    pub node: String,
    /// `fortilink` for a switch a FortiGate manages, `controller` otherwise.
    pub kind: String,
    /// The controller's interface the management runs over, where it says
    /// one: a logical interface, not the port a cable is on.
    pub via: Option<String>,
    pub evidence: Vec<Evidence>,
}

/// How a host came to be placed where it is, which says what kind of
/// place its `port` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Sighting {
    /// By a forwarding table: a switch port, a socket something is plugged
    /// into. Also a host behind a neighbour nobody collected, which the
    /// forwarding tables on the way there learned and whose port is not
    /// known.
    #[default]
    MacTable,
    /// By an ARP table: the interface whose network the host is in (a
    /// routed port, a VLAN interface, a firewall's zone interface), which
    /// says that the host exists and nothing about what it is plugged into.
    Arp,
    /// As a wireless client, by a controller's or an access point's own
    /// list: on the access point it is associated with, on the interface
    /// its network is behind, or behind a neighbour nobody collected. The
    /// port is the wireless network or that interface, never a socket.
    Wireless,
    /// By a firewall's or router's own list of the hosts it serves (its
    /// leases, the devices it has identified) and by no table: on the
    /// interface the list has the host on. The list says the host was
    /// there, not that it answers now.
    DeviceList,
}

/// A host that announced nothing about itself, at the place it was seen.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Endpoint {
    pub switch: String,
    /// Empty where the host is behind a neighbour nobody collected, whose
    /// ports were not read.
    pub port: String,
    pub mac: String,
    pub ip: Option<String>,
    pub vlan: Option<String>,
    /// A locally administered MAC, as a phone's or laptop's private address
    /// is: placed where it is seen, but it says nothing about which device
    /// it is, and the next run may see another.
    pub randomized: bool,
    /// How it was placed here. A graph serialised before this was
    /// recorded leaves it out, which a reader takes as a forwarding table.
    pub source: Sighting,
    /// The access point a wireless client is on, by its node, where a row
    /// says which: a controller's list that names it, or a lease that
    /// gives its serial. None for a client placed on the access point
    /// itself, and where nothing says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_point: Option<String>,
}

/// A MAC a switch learned only on ports that lead to other collected
/// switches, and on no edge port: the switch it hangs off did not report
/// it, so where it is plugged in is not known, and it is not placed on the
/// way there.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Unplaced {
    pub mac: String,
    pub ip: Option<String>,
    /// (switch node, port) for each place it was learned in transit.
    pub seen_on: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    /// Stack, virtual chassis, VSS/SVL, VSF: several boxes that are one node.
    Stack,
    /// Firewall or router HA: separate nodes, one cluster.
    HaCluster,
    /// vPC, MLAG, VSX: two separate switches that answer as one pair.
    Mlag,
}

/// Boxes that belong together, each kind kept apart from the others.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Group {
    pub kind: GroupKind,
    /// The stack's or pair's kind, or the cluster's mode, where said.
    pub name: Option<String>,
    /// The nodes in it: one for a stack, each member for a cluster or pair.
    pub nodes: Vec<String>,
    /// The members as their own tables name them: stack member numbers,
    /// cluster serials, the pair's peer.
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    pub l3: Vec<L3Adjacency>,
    pub l3_segments: Vec<L3Segment>,
    pub overlays: Vec<Overlay>,
    pub endpoints: Vec<Endpoint>,
    pub unplaced: Vec<Unplaced>,
    pub groups: Vec<Group>,
    /// What each controller administers with no port named at either end.
    pub managed: Vec<Managed>,
    pub findings: Vec<Finding>,
    /// Neighbours that advertised no address and were given one from a
    /// table, by node id: which device's table, which kind of table and
    /// which MAC said so.
    pub arp_addresses: BTreeMap<String, TableAddress>,
    /// Each collected node's own tables in the crawl's shapes (spanning
    /// tree, port states, VLAN modes, VLANs, counters, uptime), by node id, for the
    /// crawl view. Not part of the graph as it is written out.
    #[serde(skip)]
    pub details: BTreeMap<String, crate::details::NodeDetails>,
}

impl Graph {
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Whether the device itself named a neighbour over CDP or LLDP: only
    /// then does its not naming a device say anything of that device. A
    /// cable another device's table gave it is not its own word.
    pub fn names_neighbours(&self, node: &Node) -> bool {
        self.links
            .iter()
            .filter(|l| matches!(l.kind, LinkKind::Cdp | LinkKind::Lldp))
            .filter(|l| l.a.node == node.id || l.b.node == node.id)
            .flat_map(|l| &l.evidence)
            .any(|e| node.device_ids.contains(&e.device))
    }
}

#[cfg(test)]
mod tests {
    use super::{LinkKind, Row};

    /// Every kind of link is a cable except the way out a default route
    /// names; the kinds serialise under the names the store and the page
    /// know them by.
    #[test]
    fn every_link_kind_is_a_cable_but_the_way_out() {
        let kinds = [
            (LinkKind::Cdp, "cdp", true),
            (LinkKind::Lldp, "lldp", true),
            (LinkKind::Api, "api", true),
            (LinkKind::InferredMac, "inferred_mac", true),
            (LinkKind::Stp, "stp", true),
            (LinkKind::Lacp, "lacp", true),
            (LinkKind::Heartbeat, "heartbeat", true),
            (LinkKind::Fdb, "fdb", true),
            (LinkKind::Description, "description", true),
            (LinkKind::Manual, "manual", true),
            (LinkKind::DefaultRoute, "default_route", false),
        ];
        for (kind, name, cable) in kinds {
            assert_eq!(serde_json::to_value(kind).unwrap(), name);
            assert_eq!(kind.is_cable(), cable, "{name}");
        }
    }

    fn row(v: &str) -> Row {
        let mut r = Row::default();
        r.columns.insert("x".into(), v.into());
        r
    }

    /// A joined list splits on commas; a bare space splits only
    /// between things that look like interfaces or addresses, so a Windows
    /// `Ethernet 2` or a `Port-channel 1` stays one name.
    #[test]
    fn a_name_with_a_space_is_one_item() {
        assert_eq!(row("Ethernet 2").list("x"), vec!["Ethernet 2"]);
        assert_eq!(row("Port-channel 1").list("x"), vec!["Port-channel 1"]);
        assert_eq!(
            row("Ethernet 2, Wi-Fi 3").list("x"),
            vec!["Ethernet 2", "Wi-Fi 3"]
        );
        assert_eq!(row("Gi1/0/1 Gi1/0/2").list("x"), vec!["Gi1/0/1", "Gi1/0/2"]);
        assert_eq!(
            row("192.0.2.1 192.0.2.2").list("x"),
            vec!["192.0.2.1", "192.0.2.2"]
        );
        assert_eq!(
            row("ge-0/0/0.0, ge-0/0/1.0").list("x"),
            vec!["ge-0/0/0.0", "ge-0/0/1.0"]
        );
        assert!(row("  ").list("x").is_empty());
    }

    /// A port named with a space is one port, and the first of several
    /// ports is the first whole name.
    #[test]
    fn the_first_item_of_a_list_is_a_whole_name() {
        assert_eq!(row("Port 3").first("x").as_deref(), Some("Port 3"));
        assert_eq!(
            row("Gi1/0/1 Gi1/0/2").first("x").as_deref(),
            Some("Gi1/0/1")
        );
        assert_eq!(
            row("Gi1/0/1,Gi1/0/2").first("x").as_deref(),
            Some("Gi1/0/1")
        );
        assert_eq!(row(" ").first("x"), None);
    }
}
