//! What a collected device's own tables say about its ports, in the shapes
//! a crawl reports them (`corelens_discover`): spanning tree per instance
//! with each port's role and state, every port's link state, each port's
//! VLAN mode, the VLANs, each interface's error counters, and how long
//! the device has been up. A finding, a
//! role and the inventory read these from a device whichever engine
//! collected it; without them a redundant uplink that spanning tree blocks
//! is a loop nothing blocks, and an access switch has no access ports.
//!
//! Rows are read by what they say and not by which platform said it. The
//! table normaliser has already given the columns one name; each role,
//! state and status word is read in every spelling the catalogs' parsers
//! produce, and a port is named as the view names the same port on a
//! neighbour entry, so the two are one string. Error counters are read
//! under each platform's own names for them.

use std::collections::{BTreeMap, BTreeSet};

use corelens_discover::classify::classify;
use corelens_discover::counters::PortCounters;
use corelens_discover::stp::{role_as_printed, state_as_printed, StpInstance, StpPort};
use corelens_discover::types::DeviceClass;
use corelens_discover::vlans::{expand_vlan_list, PortStatus, PortVlans, Vlan};
use serde_json::Value;

use crate::identity::Identities;
use crate::ifname::{canonical, canonical_in, key, mac, parse, short, Class, Dialect};
use crate::links::Ports;
use crate::model::*;

/// One collected device's tables, as a crawl reports them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeDetails {
    pub spanning_tree: Vec<StpInstance>,
    /// The device says it runs no spanning tree.
    pub spanning_tree_off: bool,
    pub ports: Vec<PortStatus>,
    pub port_vlans: Vec<PortVlans>,
    pub vlans: Vec<Vlan>,
    pub uptime_seconds: Option<u64>,
    pub counters: Vec<PortCounters>,
    /// The default gateway it is set with, on a switch that does not route.
    pub default_gateway: Option<String>,
    /// Addresses it answers for or has heard that are nobody's own.
    pub virtual_addresses: Vec<corelens_discover::virtual_address::VirtualAddress>,
}

/// Each collected node's tables into `graph.details`.
pub fn device_details(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    let ports = Ports::of(devices, ids);
    for d in devices {
        let Some(node) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        let naming = Naming {
            dialect: Dialect::of(d.os.as_deref()),
            node,
            ports: &ports,
        };
        let vlans = vlans(d);
        let known: BTreeSet<u16> = vlans.iter().map(|v| v.id).collect();
        let port_vlans = port_vlans(d, &naming, &known);
        let spanning_tree = spanning_tree(d, &naming);
        let found = NodeDetails {
            spanning_tree_off: spanning_tree.is_empty() && d.rows("stp").iter().any(runs_none),
            spanning_tree,
            ports: port_states(d, &naming, &port_vlans),
            port_vlans,
            vlans,
            uptime_seconds: d.rows("device").iter().find_map(uptime_of),
            counters: counters(d, &naming),
            default_gateway: crate::identity::stated_gateway(d).map(|(ip, _)| ip.to_string()),
            // Read over every device at once (`virtuals`).
            virtual_addresses: Vec::new(),
        };
        // A box that runs spanning tree on its ports or has ports in
        // access or trunk mode is a switch, where neither its model nor
        // what it advertises says what it is, and whether it routes or
        // not: a layer-3 switch does both. One that only learns addresses
        // in a forwarding table is a switch where it does not route: a
        // router bridges its LAN ports and learns the hosts there too.
        let has_switch_ports = found.spanning_tree.iter().any(|i| !i.ports.is_empty())
            || found
                .port_vlans
                .iter()
                .any(|p| p.mode == "access" || p.mode == "trunk");
        let learns_addresses = !d.rows("mac_table").is_empty();
        // A router takes a switch module, or has a few switch ports beside
        // its own, and those run spanning tree and hold VLANs as a switch's
        // do. An interface for a line that is not Ethernet is a router's.
        let kind = if has_a_wan_interface(d) {
            "router"
        } else {
            "switch"
        };
        if let Some(n) = graph.nodes.iter_mut().find(|n| n.id == *node) {
            if (has_switch_ports || (learns_addresses && !routes_itself(d, n)))
                && n.role.is_none()
                && classify(n.platform.as_deref(), &n.capabilities, n.version.as_deref())
                    == DeviceClass::Unknown
            {
                n.role = Some(kind.into());
            }
        }
        // One box collected twice: the first reading of each table.
        let kept = graph.details.entry(node.clone()).or_default();
        if kept.spanning_tree.is_empty() {
            kept.spanning_tree_off |= found.spanning_tree_off;
            kept.spanning_tree = found.spanning_tree;
        }
        kept.spanning_tree_off &= kept.spanning_tree.is_empty();
        if kept.ports.is_empty() {
            kept.ports = found.ports;
        }
        if kept.port_vlans.is_empty() {
            kept.port_vlans = found.port_vlans;
        }
        if kept.vlans.is_empty() {
            kept.vlans = found.vlans;
        }
        kept.uptime_seconds = kept.uptime_seconds.or(found.uptime_seconds);
        if kept.counters.is_empty() {
            kept.counters = found.counters;
        }
        kept.default_gateway = kept.default_gateway.take().or(found.default_gateway);
    }
    // A bridge address two boxes both give is a pair's shared one (two vPC
    // peers answer spanning tree as one bridge): it names neither box.
    let mut holders: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (node, d) in &graph.details {
        for a in d
            .spanning_tree
            .iter()
            .filter_map(|i| i.bridge_address.clone())
        {
            holders.entry(a).or_default().insert(node.clone());
        }
    }
    for d in graph.details.values_mut() {
        for i in &mut d.spanning_tree {
            if i.bridge_address
                .as_ref()
                .is_some_and(|a| holders.get(a).is_some_and(|n| n.len() > 1))
            {
                i.bridge_address = None;
            }
        }
    }
}

/// Whether a device lists an interface for a line that is not Ethernet: a
/// serial line, ISDN, ATM, a DSL dialer or a cellular modem. Cisco's
/// interface references give these to routers; the switches this rule is
/// asked about have none.
fn has_a_wan_interface(d: &DeviceIn) -> bool {
    const WAN: [&str; 6] = ["serial", "dialer", "cellular", "atm", "bri", "async"];
    d.rows("interface")
        .iter()
        .filter_map(|r| r.get("name"))
        .chain(
            d.rows("ip_address")
                .iter()
                .filter_map(|r| r.get("interface")),
        )
        .any(|name| {
            let name = name.trim().to_ascii_lowercase();
            WAN.iter().any(|w| {
                name.strip_prefix(w)
                    .is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()))
            })
        })
}

/// Whether a device's own tables show it routing: it has a neighbour of a
/// routing protocol, holds a route by a next hop to somewhere that is not
/// the default, or stands between two subnets, with an address on each of
/// two interfaces and a neighbour its ARP table has resolved on each. A
/// switch that does not route has one address to be managed at, its own
/// subnet and a default route; its out-of-band port is no second subnet,
/// and neither is an address left on an interface it reaches nothing by.
fn routes_itself(d: &DeviceIn, node: &Node) -> bool {
    if !d.rows("routing_neighbor").is_empty() {
        return true;
    }
    let its_own = |proto: &str| {
        let p = proto.trim_end_matches('*').trim().to_ascii_lowercase();
        matches!(p.as_str(), "c" | "l" | "local" | "attached")
            || p.starts_with("connected")
            || p.starts_with("direct")
    };
    let elsewhere = d
        .rows("route")
        .iter()
        .filter_map(crate::identity::route_of)
        .any(|r| {
            !r.next_hops.is_empty()
                && !its_own(&r.proto)
                && r.prefix != "0.0.0.0/0"
                && r.prefix != "::/0"
        });
    if elsewhere {
        return true;
    }
    let own = |ip: &str| node.addresses.iter().any(|(mine, ..)| mine == ip.trim());
    let resolved: BTreeSet<String> = d
        .rows("arp")
        .iter()
        .filter(|r| r.get("mac").and_then(mac).is_some())
        .filter(|r| r.get("ip").is_some_and(|ip| !own(ip)))
        .filter_map(|r| r.get("interface"))
        .map(key)
        .collect();
    // A host address is a loopback's, and a link-local one is on every
    // interface that speaks IPv6: neither is a subnet it stands on.
    let stands_on: BTreeSet<String> = node
        .addresses
        .iter()
        .filter(|(ip, _, len, _)| {
            ip.parse::<std::net::IpAddr>().is_ok_and(|a| match a {
                std::net::IpAddr::V4(v4) => !v4.is_link_local() && *len != Some(32),
                std::net::IpAddr::V6(v6) => {
                    (v6.segments()[0] & 0xffc0) != 0xfe80 && *len != Some(128)
                }
            })
        })
        .filter_map(|(_, iface, _, _)| iface.as_deref())
        .filter(|i| !crate::l3::is_mgmt(Some(i)))
        .map(key)
        .filter(|i| resolved.contains(i))
        .collect();
    stands_on.len() >= 2
}

/// How one device's ports are named.
struct Naming<'a> {
    dialect: Dialect,
    node: &'a str,
    ports: &'a Ports,
}

/// The generic long forms that name a socket or a bundle of them, for a
/// device whose OS has no naming rules here.
const PORT_WORDS: &[&str] = &[
    "FourHundredGigE",
    "HundredGigE",
    "FortyGigabitEthernet",
    "TwentyFiveGigE",
    "TenGigabitEthernet",
    "FiveGigabitEthernet",
    "TwoGigabitEthernet",
    "GigabitEthernet",
    "FastEthernet",
    "Ethernet",
    "Port-channel",
    "Bundle-Ether",
];

impl Naming<'_> {
    /// The device's own long name for a port, however a table spells it.
    fn long(&self, raw: &str) -> String {
        self.ports
            .find(self.node, raw)
            .unwrap_or_else(|| canonical_in(self.dialect, raw))
    }

    /// As the view writes the port on a neighbour entry.
    fn shown(&self, raw: &str) -> String {
        short(&self.long(raw))
    }

    fn key(&self, raw: &str) -> String {
        key(&self.long(raw))
    }

    /// A socket or a bundle of them: not a VLAN interface, a loopback, a
    /// tunnel, a management port or a sub-interface. A name this OS's
    /// rules do not know is one where it is a bare number (`24`, `1:25`)
    /// or the generic reading knows its word.
    fn is_port(&self, raw: &str) -> bool {
        let p = parse(self.dialect, raw);
        if p.sub.is_some() {
            return false;
        }
        match p.class {
            Class::Ethernet | Class::Aggregate => true,
            Class::Other => {
                let t = raw.trim();
                let long = canonical(t);
                t.starts_with(|c: char| c.is_ascii_digit())
                    || PORT_WORDS.iter().any(|w| long.starts_with(w))
            }
            _ => false,
        }
    }
}

/// A JSON leaf as text: a string trimmed, a number or a truth as written.
fn leaf(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// What a row keeps outside its columns under `key`; a list joined by commas.
fn kept(r: &Row, key: &str) -> Option<String> {
    match r.extra.get(key)? {
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().filter_map(leaf).collect();
            (!parts.is_empty()).then(|| parts.join(","))
        }
        other => leaf(other),
    }
}

/// A row's value under the first of `keys` it has, a column before what
/// the row keeps outside its columns.
fn said(r: &Row, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| {
        r.get(k)
            .map(|v| v.trim().to_string())
            .or_else(|| kept(r, k))
    })
}

// ------------------------------------------------------------ spanning tree

/// One name for an instance however a command spells it: `VLAN0010`,
/// `VL10` and `10` are one tree, as are `MST0000` and `0`. A device runs
/// its trees per VLAN or as MST instances, never both, so the number is
/// enough.
pub(crate) fn instance_key(raw: &str) -> String {
    let t = raw.trim().to_ascii_lowercase();
    let digits = ["vlan", "vl", "mst"]
        .iter()
        .find_map(|p| t.strip_prefix(p))
        .unwrap_or(&t);
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        let n = digits.trim_start_matches('0');
        return if n.is_empty() { "0" } else { n }.to_string();
    }
    t
}

/// The MAC of a bridge, from its address or from a whole bridge ID written
/// as sixteen hex digits (priority, then address).
fn bridge_mac(raw: &str) -> Option<String> {
    mac(raw).or_else(|| {
        let t = raw.trim();
        let hex: String = t.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        let plain = t
            .chars()
            .all(|c| c.is_ascii_hexdigit() || matches!(c, '.' | ':' | '-'));
        (plain && hex.len() == 16).then(|| mac(&hex[4..])).flatten()
    })
}

/// Twelve hex digits as IOS prints a MAC: `0200.0c11.0040`.
fn dotted(m: &str) -> String {
    format!("{}.{}.{}", &m[0..4], &m[4..8], &m[8..12])
}

#[derive(Default)]
struct Tree {
    spellings: Vec<String>,
    protocol: Option<String>,
    root_bridge: Option<String>,
    /// The root's priority where a row names it as the root's.
    root_priority: Option<u32>,
    /// A priority on a row about the root alone.
    summary_priority: Option<u32>,
    /// A priority on a row about this bridge or one of its ports.
    own_priority: Option<u32>,
    bridge_address: Option<String>,
    root_port: Option<String>,
    root_cost: Option<u64>,
    said_root: Option<bool>,
    ports: Vec<(String, StpPort)>,
}

impl Tree {
    fn port(
        &mut self,
        naming: &Naming,
        name: &str,
        role: Option<String>,
        state: Option<String>,
        cost: Option<String>,
    ) {
        let role = role.map(|w| role_as_printed(&w)).unwrap_or_default();
        let state = state.map(|w| state_as_printed(&w)).unwrap_or_default();
        // Down, or with spanning tree off: it takes no part in the tree,
        // and holds nothing back.
        if role == "Disa" || (role.is_empty() && state == "DIS") {
            return;
        }
        let cost = cost.and_then(|c| c.trim().parse::<u32>().ok());
        let k = naming.key(name);
        match self.ports.iter_mut().find(|(x, _)| *x == k) {
            // The same port from a second command fills what the first left out.
            Some((_, p)) => {
                if p.role.is_empty() {
                    p.role = role;
                }
                if p.state.is_empty() {
                    p.state = state;
                }
                p.cost = p.cost.or(cost);
            }
            None => self.ports.push((
                k,
                StpPort {
                    port: naming.shown(name),
                    role,
                    state,
                    cost,
                },
            )),
        }
    }

    fn instance(self, k: &str, naming: &Naming) -> StpInstance {
        let protocol = self.protocol.map(|p| p.to_ascii_lowercase());
        let says = |w: &str| protocol.as_deref().is_some_and(|p| p.contains(w));
        let spelt = |prefix: &str| {
            self.spellings
                .iter()
                .any(|s| s.to_ascii_lowercase().starts_with(prefix))
        };
        let mst = spelt("mst") || says("mst");
        // A numbered tree is a VLAN's where its name or its protocol says
        // so, and on the platforms whose trees are per VLAN unless MST.
        let per_vlan = !mst
            && (spelt("vl")
                || says("pvst")
                || says("vstp")
                || matches!(
                    naming.dialect,
                    Dialect::Ios | Dialect::Nxos | Dialect::Fastiron
                ));
        let (instance, vlan) = match k.parse::<u16>() {
            Ok(n) if per_vlan && (1..=4094).contains(&n) => (format!("VLAN{n:04}"), Some(n)),
            Ok(n) if mst => (format!("MST{n}"), None),
            _ => (
                self.spellings
                    .first()
                    .cloned()
                    .unwrap_or_else(|| k.to_string()),
                None,
            ),
        };
        let bridge = self.bridge_address.as_deref().and_then(mac);
        let root = self.root_bridge.as_deref().and_then(bridge_mac);
        let is_root = self.said_root.unwrap_or(match (&bridge, &root) {
            (Some(b), Some(r)) => b == r,
            // No address of its own given: the root pays nothing to reach
            // the root and has no port towards it.
            _ => self.root_cost == Some(0) && self.root_port.is_none() && root.is_some(),
        });
        StpInstance {
            instance,
            vlan,
            protocol,
            root_bridge: root
                .as_deref()
                .map(dotted)
                .or(self.root_bridge.map(|r| r.to_ascii_lowercase())),
            root_priority: self
                .root_priority
                .or(self.summary_priority)
                .or(self.own_priority.filter(|_| is_root)),
            is_root,
            // In the device's own long form, as a crawl reads it off the
            // tree's own lines.
            root_port: self.root_port.filter(|_| !is_root).map(|p| naming.long(&p)),
            bridge_address: bridge.as_deref().map(dotted),
            ports: self
                .ports
                .into_iter()
                .map(|(_, p)| p)
                .filter(|p| !(p.role.is_empty() && p.state.is_empty()))
                .collect(),
        }
    }
}

/// The ports NX-OS's JSON keeps inside a tree's own row
/// (`TABLE_port.ROW_port`, one object or a list of them).
fn nested_ports(r: &Row) -> Vec<&Value> {
    let Some(table) = r.extra.get("table_port").or(r.extra.get("TABLE_port")) else {
        return Vec::new();
    };
    match table.get("ROW_port").or(table.get("row_port")) {
        Some(Value::Array(rows)) => rows.iter().collect(),
        Some(one @ Value::Object(_)) => vec![one],
        _ => Vec::new(),
    }
}

/// A row that is a device's word that it runs no spanning tree
/// (`corelens_collect::tables::NO_SPANNING_TREE`), and no tree's.
fn runs_none(r: &Row) -> bool {
    r.columns.is_empty() && kept(r, "protocol").as_deref() == Some("none")
}

fn spanning_tree(d: &DeviceIn, naming: &Naming) -> Vec<StpInstance> {
    let mut trees: Vec<(String, Tree)> = Vec::new();
    for r in d.rows("stp").iter().filter(|r| !runs_none(r)) {
        let raw = said(r, &["instance", "tree_id"]).unwrap_or_default();
        let k = instance_key(&raw);
        let at = match trees.iter().position(|(x, _)| *x == k) {
            Some(i) => i,
            None => {
                trees.push((k, Tree::default()));
                trees.len() - 1
            }
        };
        let tree = &mut trees[at].1;
        if !raw.is_empty() && !tree.spellings.contains(&raw) {
            tree.spellings.push(raw);
        }
        let own_bridge = said(r, &["bridge_mac"]);
        let port = r.get("interface").map(str::to_string);
        let number = |keys: &[&str]| said(r, keys).and_then(|v| v.trim().parse::<u32>().ok());
        if tree.protocol.is_none() {
            tree.protocol = said(r, &["protocol", "stp_protocol"]);
        }
        if tree.root_bridge.is_none() {
            tree.root_bridge = said(r, &["root_bridge", "tree_designated_root"]);
        }
        if tree.root_priority.is_none() {
            tree.root_priority = number(&[
                "root_bridge_priority",
                "tree_designated_root_priority",
                "root_priority",
            ]);
        }
        // The one priority column is the root's on a row about the root
        // alone, and this bridge's on a row about it or one of its ports.
        if own_bridge.is_some() || port.is_some() {
            tree.own_priority = tree.own_priority.or(number(&["bridge_prio"]));
        } else if said(r, &["root_bridge"]).is_some() {
            tree.summary_priority = tree.summary_priority.or(number(&["bridge_prio"]));
        }
        if tree.bridge_address.is_none() {
            tree.bridge_address = own_bridge;
        }
        if let Some(p) = said(r, &["root_port"]) {
            let low = p.to_ascii_lowercase();
            if low.contains("root") {
                // NX-OS: `This bridge is the root`.
                tree.said_root = Some(true);
            } else if !matches!(low.as_str(), "0" | "none" | "-" | "--" | "n/a") {
                tree.root_port.get_or_insert(p);
            }
        }
        if tree.root_cost.is_none() {
            tree.root_cost = said(r, &["root_cost"]).and_then(|v| v.trim().parse().ok());
        }
        if let Some(v) = said(r, &["is_root"]) {
            tree.said_root.get_or_insert(matches!(
                v.to_ascii_lowercase().as_str(),
                "true" | "yes" | "1"
            ));
        }
        if let Some(name) = &port {
            tree.port(
                naming,
                name,
                said(r, &["role"]),
                said(r, &["state"]),
                said(r, &["cost"]),
            );
        }
        for p in nested_ports(r) {
            let field = |k: &str| p.get(k).and_then(leaf);
            if let Some(name) = field("if_index").or_else(|| field("interface")) {
                tree.port(
                    naming,
                    &name,
                    field("port_role"),
                    field("port_state"),
                    field("port_cost"),
                );
            }
        }
    }
    // Rows that name no instance cannot be told apart where others do.
    let named = trees.iter().any(|(k, _)| !k.is_empty());
    trees
        .into_iter()
        .filter(|(k, _)| !(named && k.is_empty()))
        .map(|(k, t)| t.instance(&k, naming))
        .filter(|i| !i.ports.is_empty() || i.root_bridge.is_some())
        .collect()
}

// ------------------------------------------------------------------- ports

/// The words a status listing gives a port (`show interfaces status`).
const STATUS_WORDS: &[&str] = &[
    "connected",
    "notconnect",
    "notconnec",
    "disabled",
    "err-disabled",
    "sfpabsent",
    "xcvrabsen",
    "monitoring",
    "inactive",
    "suspended",
];

/// Whether a row is a port's line of a status listing.
fn status_line(r: &Row) -> bool {
    ["admin", "oper"]
        .iter()
        .filter_map(|c| r.get(c))
        .any(|w| STATUS_WORDS.contains(&w.trim().to_ascii_lowercase().as_str()))
}

/// How much of a port's state a row tells, best first: its line of a
/// status listing, a row with speed or duplex, one with the link's state.
fn rank(r: &Row) -> u8 {
    if status_line(r) {
        0
    } else if r.get("duplex").is_some() || r.get("speed").is_some() {
        1
    } else if r.get("oper").is_some() {
        2
    } else {
        3
    }
}

/// A port's state in a crawl's four words (`connected`, `notconnect`,
/// `disabled`, `err-disabled`) from a row's administrative and operational
/// columns, which hold each platform's own words. `None` where the row
/// does not say whether the link is up.
fn link_state(admin: &str, oper: &str) -> Option<&'static str> {
    // Comware and VRP mark a word: `UP(s)` is up, `*down` is shut by hand,
    // `^down` is a standby port.
    let word = |s: &str| {
        s.trim()
            .to_ascii_lowercase()
            .split('(')
            .next()
            .unwrap_or("")
            .trim()
            .trim_start_matches('^')
            .to_string()
    };
    let (a, o) = (word(admin), word(oper));
    let either = |test: &dyn Fn(&str) -> bool| test(&a) || test(&o);
    if either(&|w| w.contains("err-disable") || w.contains("errdisable")) {
        return Some("err-disabled");
    }
    if either(&|w| {
        w.contains("administratively")
            || w.starts_with('*')
            || matches!(
                w,
                "admin down" | "admin-down" | "disabled" | "disable" | "shutdown" | "adm"
            )
    }) {
        return Some("disabled");
    }
    if either(&|w| matches!(w, "connected" | "monitoring")) {
        return Some("connected");
    }
    if either(&|w| {
        matches!(
            w,
            "notconnect"
                | "notconnec"
                | "not connected"
                | "sfpabsent"
                | "xcvrabsen"
                | "inactive"
                | "suspended"
        )
    }) {
        return Some("notconnect");
    }
    match o.as_str() {
        "up" | "active" => Some("connected"),
        "down" | "lowerlayerdown" | "notpresent" | "ready" => Some("notconnect"),
        // Down while enabled, with nothing said of the link: the link.
        _ => (a == "down").then_some("notconnect"),
    }
}

/// What one row says of its port's link. Most listings give the link's
/// status in the column the administrative state shares, with the line
/// protocol beside it or nothing: a lone `up` there is the link where the
/// row describes the port itself (its speed, duplex, MAC, MTU or mode),
/// and says nothing of the link on a bare list of enabled interfaces.
fn row_state(r: &Row) -> Option<&'static str> {
    // ProCurve's listing has a column of its own for a port shut by hand.
    if kept(r, "enabled").is_some_and(|e| e.eq_ignore_ascii_case("no")) {
        return Some("disabled");
    }
    let admin = r.get("admin").unwrap_or("");
    let oper = r.get("oper").map(str::to_string).or_else(|| {
        ["proto", "line_protocol_status", "line_protocol"]
            .iter()
            .find_map(|k| kept(r, k))
    });
    link_state(admin, oper.as_deref().unwrap_or("")).or_else(|| {
        let described = ["speed", "duplex", "mac", "mtu", "mode"]
            .iter()
            .any(|c| r.get(c).is_some());
        (oper.is_none() && described && admin.trim().eq_ignore_ascii_case("up"))
            .then_some("connected")
    })
}

fn port_states(d: &DeviceIn, naming: &Naming, modes: &[PortVlans]) -> Vec<PortStatus> {
    let mut order: Vec<String> = Vec::new();
    let mut rows: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
    for r in d.rows("interface") {
        let Some(name) = r.get("name").filter(|n| naming.is_port(n)) else {
            continue;
        };
        let k = naming.key(name);
        if !rows.contains_key(&k) {
            order.push(k.clone());
        }
        rows.entry(k).or_default().push(r);
    }
    let mode_of: BTreeMap<&str, &PortVlans> = modes.iter().map(|m| (m.port.as_str(), m)).collect();
    let mut out = Vec::new();
    for k in order {
        let mut mine = rows.remove(&k).unwrap_or_default();
        mine.sort_by_key(|r| rank(r));
        let Some(status) = mine.iter().find_map(|r| row_state(r)) else {
            continue;
        };
        let port = naming.shown(mine[0].get("name").unwrap_or(""));
        let first = |col: &str| {
            mine.iter()
                .find_map(|r| r.get(col))
                .unwrap_or("")
                .trim()
                .to_string()
        };
        let line = mine.iter().find(|r| status_line(r));
        // A status listing's own description sits beside the port's name
        // under the same word, so it is kept outside the columns.
        let description = mine
            .iter()
            .find_map(|r| r.get("descr").map(|t| t.trim().to_string()))
            .or_else(|| mine.iter().find_map(|r| kept(r, "description")))
            .or_else(|| line.and_then(|r| kept(r, "name")))
            .unwrap_or_default();
        let vlan = match mode_of.get(port.as_str()) {
            Some(m) if m.mode == "access" => m.vlan.map(|v| v.to_string()).unwrap_or_default(),
            Some(m) => m.mode.clone(),
            None => String::new(),
        };
        let media = line
            .and_then(|r| r.get("mode"))
            .filter(|m| *m != "--" && mode_word(m).is_none())
            .unwrap_or("")
            .to_string();
        out.push(PortStatus {
            port,
            description,
            status: status.to_string(),
            vlan,
            duplex: first("duplex"),
            speed: first("speed"),
            media,
        });
    }
    out
}

// ---------------------------------------------------------------- counters

/// A count a row gives under the first of `keys` it has: `1,204` is 1204.
fn count(r: &Row, keys: &[&str]) -> Option<u64> {
    let text = said(r, keys)?;
    let digits: String = text
        .trim()
        .chars()
        .filter(|c| *c != ',')
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// Each interface's error counters, from the first row that counts its
/// errors, under the names the platforms' parsers give them. The port is
/// in the device's own long form, as a crawl reads it off `show
/// interfaces`; a counter a platform's listing does not print is 0.
fn counters(d: &DeviceIn, naming: &Naming) -> Vec<PortCounters> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::new();
    for r in d.rows("interface") {
        let Some(name) = r.get("name") else { continue };
        let input = count(
            r,
            &[
                "input_errors",
                "eth_inerr",
                "rx_errors",
                "inerrors",
                "inputerrors",
                "in_errors",
            ],
        );
        let crc = count(
            r,
            &[
                "crc",
                "eth_crc",
                "rx_crc_fcs",
                "inputcrcerrors",
                "crc_errors",
            ],
        );
        let output = count(
            r,
            &[
                "output_errors",
                "eth_outerr",
                "tx_errors",
                "outerrors",
                "outputerrors",
                "out_errors",
            ],
        );
        if input.is_none() && crc.is_none() && output.is_none() {
            continue;
        }
        if !seen.insert(naming.key(name)) {
            continue;
        }
        let both = |a: Option<&str>, b: Option<&str>| match (a, b) {
            (Some(a), Some(b)) if !a.trim().is_empty() && !b.trim().is_empty() => {
                Some(format!("{}, {}", a.trim(), b.trim()))
            }
            _ => None,
        };
        out.push(PortCounters {
            port: naming.long(name),
            input_errors: input.unwrap_or(0),
            crc: crc.unwrap_or(0),
            output_errors: output.unwrap_or(0),
            collisions: count(
                r,
                &["collisions", "eth_coll", "tx_collision", "outputcollisions"],
            )
            .unwrap_or(0),
            resets: count(r, &["interface_resets", "resets", "eth_reset_cntr"]).unwrap_or(0),
            output_drops: count(
                r,
                &[
                    "queue_output_drops",
                    "output_drops",
                    "eth_outdiscard",
                    "tx_dropped",
                ],
            )
            .unwrap_or(0),
            duplex_speed: both(r.get("duplex"), r.get("speed")),
        });
    }
    out
}

// -------------------------------------------------------------- VLAN modes

/// `trunk`, `access` or `routed` from a switchport mode in a device's own
/// words: `static access`, `trunk (member of bundle Po1)`.
fn mode_word(text: &str) -> Option<&'static str> {
    let w = text.trim().to_ascii_lowercase();
    if w.contains("trunk") {
        Some("trunk")
    } else if w.contains("access") {
        Some("access")
    } else if w == "routed" {
        Some("routed")
    } else {
        None
    }
}

/// The mode a row states for its port: as the port runs now before how it
/// is set, so a port set to trunk and down is still a trunk.
fn stated_mode(r: &Row) -> Option<&'static str> {
    let texts = [
        r.get("mode").map(str::to_string),
        kept(r, "oper_mode"),
        kept(r, "mode"),
        kept(r, "admin_mode"),
    ];
    if let Some(m) = texts.iter().flatten().find_map(|t| mode_word(t)) {
        return Some(m);
    }
    // A switchport listing's row for a port that is no switchport.
    let listing = r.get("admin").is_none() && r.get("oper").is_none();
    let off = |t: Option<String>| t.is_some_and(|t| t.eq_ignore_ascii_case("disabled"));
    if listing && (off(kept(r, "switchport")) || off(r.get("mode").map(str::to_string))) {
        return Some("routed");
    }
    // Comware's and VRP's brief listing gives the link type as a letter.
    match r.get("mode") {
        Some("A") => Some("access"),
        Some("T") => Some("trunk"),
        _ => None,
    }
}

/// A VLAN number at the start of a value: `1`, `1 (default)`.
fn vlan_number(text: Option<String>) -> Option<u16> {
    let text = text?;
    let digits: String = text
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok().filter(|v| (1..=4094).contains(v))
}

/// The VLANs a trunk carries, from the first list given: those of them
/// the device has, where its VLANs were read.
fn carried(lists: &[Option<String>], known: &BTreeSet<u16>) -> Vec<u16> {
    let Some(text) = lists.iter().flatten().find(|t| !t.trim().is_empty()) else {
        return Vec::new();
    };
    let mut vlans = if text.trim().eq_ignore_ascii_case("all") {
        expand_vlan_list("1-4094")
    } else {
        expand_vlan_list(text)
    };
    if !known.is_empty() {
        vlans.retain(|v| known.contains(v));
    }
    vlans
}

/// Whether a VLAN list was read at all: `none`, or one that names VLANs.
/// Where what a trunk carries of such a list is empty, it carries nothing.
fn list_read(lists: &[Option<String>]) -> bool {
    lists
        .iter()
        .flatten()
        .find(|t| !t.trim().is_empty())
        .is_some_and(|t| {
            let t = t.trim();
            t.eq_ignore_ascii_case("none")
                || t.eq_ignore_ascii_case("all")
                || !expand_vlan_list(t).is_empty()
        })
}

/// The ports that hold an address of the device's own. Such a port is
/// routed whatever a VLAN listing says it would carry: a switch's own port
/// to its processor (a FortiSwitch's `internal`) is listed with allowed
/// VLANs like a trunk, and no cable is ever plugged into it.
fn addressed(d: &DeviceIn, naming: &Naming) -> BTreeSet<String> {
    d.rows("ip_address")
        .iter()
        .filter(|r| {
            r.get("ip")
                .map(|ip| ip.split('/').next().unwrap_or(ip).trim())
                .and_then(|ip| ip.parse::<std::net::IpAddr>().ok())
                .is_some_and(|a| !a.is_unspecified())
        })
        .filter_map(|r| r.get("interface"))
        // Junos writes a port's address on its unit (`ge-0/0/0.0`).
        .map(|n| match n.rsplit_once('.') {
            Some((port, unit))
                if naming.dialect == Dialect::Junos
                    && !unit.is_empty()
                    && unit.chars().all(|c| c.is_ascii_digit()) =>
            {
                port
            }
            _ => n,
        })
        .filter(|n| naming.is_port(n))
        .map(|n| naming.key(n))
        .collect()
}

fn port_vlans(d: &DeviceIn, naming: &Naming, known: &BTreeSet<u16>) -> Vec<PortVlans> {
    let mut out: Vec<(String, PortVlans)> = Vec::new();
    let addressed = addressed(d, naming);
    // What the device says each port is.
    for r in d.rows("interface") {
        let Some(name) = r.get("name").filter(|n| naming.is_port(n)) else {
            continue;
        };
        let Some(mode) = stated_mode(r) else { continue };
        let k = naming.key(name);
        if out.iter().any(|(x, _)| *x == k) {
            continue;
        }
        let mode = if addressed.contains(&k) {
            "routed"
        } else {
            mode
        };
        let (vlan, trunk_vlans, carries_none) = match mode {
            "access" => (
                vlan_number(said(r, &["vlan", "access_vlan", "pvid"])),
                Vec::new(),
                false,
            ),
            "trunk" => {
                let lists = [
                    said(r, &["trunking_vlans"]),
                    said(r, &["allowed_vlans"]),
                    said(r, &["trunk_vlans"]),
                    said(r, &["allowedvlans"]),
                ];
                let vlans = carried(&lists, known);
                let none = vlans.is_empty() && list_read(&lists);
                (
                    vlan_number(said(r, &["native_vlan", "native", "vlan"])),
                    vlans,
                    none,
                )
            }
            _ => (None, Vec::new(), false),
        };
        out.push((
            k,
            PortVlans {
                port: naming.shown(name),
                mode: mode.to_string(),
                vlan,
                trunk_vlans,
                carries_none,
            },
        ));
    }
    // The trunk table: what a trunk carries now, and a port that trunks
    // now whatever it is set to. A row with no word on whether the port
    // is trunking says what it would carry, not what it is.
    for r in d.rows("trunk") {
        let Some(name) = r.get("interface").filter(|n| naming.is_port(n)) else {
            continue;
        };
        let trunking = r
            .get("status")
            .is_some_and(|s| s.to_ascii_lowercase().contains("trunking"));
        let k = naming.key(name);
        if addressed.contains(&k) {
            continue;
        }
        let at = match out.iter().position(|(x, _)| *x == k) {
            Some(i) if trunking || out[i].1.mode == "trunk" => i,
            None if trunking => {
                out.push((
                    k,
                    PortVlans {
                        port: naming.shown(name),
                        mode: "trunk".into(),
                        vlan: None,
                        trunk_vlans: Vec::new(),
                        carries_none: false,
                    },
                ));
                out.len() - 1
            }
            _ => continue,
        };
        let entry = &mut out[at].1;
        if entry.mode != "trunk" {
            entry.mode = "trunk".into();
            entry.vlan = None;
        }
        if let Some(native) = vlan_number(said(r, &["native_vlan"])) {
            entry.vlan = Some(native);
        }
        let now = carried(
            &[said(r, &["active_vlans"]), said(r, &["allowed_vlans"])],
            known,
        );
        if !now.is_empty() {
            entry.trunk_vlans = now;
            entry.carries_none = false;
        } else {
            // A bundle's member is allowed VLANs and forwards none of its
            // own; what says that a trunk carries nothing is what it is
            // allowed.
            let allowed = [said(r, &["allowed_vlans"])];
            if entry.trunk_vlans.is_empty()
                && list_read(&allowed)
                && carried(&allowed, known).is_empty()
            {
                entry.carries_none = true;
            }
        }
    }
    // A status listing's VLAN column, for a port nothing else described:
    // `trunk`, `routed` or the access VLAN.
    for r in d.rows("interface").iter().filter(|r| status_line(r)) {
        let Some(name) = r.get("name").filter(|n| naming.is_port(n)) else {
            continue;
        };
        let k = naming.key(name);
        if out.iter().any(|(x, _)| *x == k) {
            continue;
        }
        let Some(column) = r.get("vlan").map(|v| v.trim().to_ascii_lowercase()) else {
            continue;
        };
        let (mode, vlan) = match column.as_str() {
            "trunk" => ("trunk", None),
            "routed" => ("routed", None),
            other => match vlan_number(Some(other.to_string())) {
                Some(v) if other.chars().all(|c| c.is_ascii_digit()) => ("access", Some(v)),
                _ => continue,
            },
        };
        out.push((
            k,
            PortVlans {
                port: naming.shown(name),
                mode: mode.into(),
                vlan,
                trunk_vlans: Vec::new(),
                carries_none: false,
            },
        ));
    }
    out.into_iter().map(|(_, p)| p).collect()
}

fn vlans(d: &DeviceIn) -> Vec<Vlan> {
    let mut by: BTreeMap<u16, Vlan> = BTreeMap::new();
    for r in d.rows("vlan") {
        let Some(id) = r
            .get("vlan_id")
            .and_then(|v| v.trim().parse::<u16>().ok())
            .filter(|v| (1..=4094).contains(v))
        else {
            continue;
        };
        let v = by.entry(id).or_insert_with(|| Vlan {
            id,
            name: String::new(),
            status: String::new(),
            ports: Vec::new(),
        });
        if v.name.is_empty() {
            v.name = said(r, &["name", "vlan_name"]).unwrap_or_default();
        }
        if v.status.is_empty() {
            v.status = said(r, &["state", "vlan_status"]).unwrap_or_default();
        }
        if v.ports.is_empty() {
            v.ports = r.list("ports");
        }
        if v.ports.is_empty() {
            v.ports = kept(r, "interfaces")
                .map(|l| split_list(&l))
                .unwrap_or_default();
        }
    }
    by.into_values().collect()
}

// ------------------------------------------------------------------ uptime

/// How long the device has been up, from its row of the device table.
fn uptime_of(r: &Row) -> Option<u64> {
    let part = |keys: &[&str]| said(r, keys).and_then(|v| v.trim().parse::<u64>().ok());
    // NX-OS answers in parts, and its days are the column.
    if ["kern_uptm_hrs", "kern_uptm_mins", "kern_uptm_secs"]
        .iter()
        .any(|k| r.extra.contains_key(*k))
    {
        return Some(
            part(&["kern_uptm_days", "uptime"]).unwrap_or(0) * 86_400
                + part(&["kern_uptm_hrs"]).unwrap_or(0) * 3_600
                + part(&["kern_uptm_mins"]).unwrap_or(0) * 60
                + part(&["kern_uptm_secs"]).unwrap_or(0),
        );
    }
    if let Some(seconds) = r.get("uptime").and_then(duration) {
        return Some(seconds);
    }
    // A template that reads the parts apart and keeps no line of them.
    let mut total = 0u64;
    let mut any = false;
    for (k, seconds) in [
        ("uptime_years", 365 * 86_400),
        ("uptime_weeks", 7 * 86_400),
        ("uptime_days", 86_400),
        ("uptime_hours", 3_600),
        ("uptime_minutes", 60),
        ("uptime_seconds", 1),
    ] {
        if let Some(n) = part(&[k]) {
            total = total.saturating_add(n.saturating_mul(seconds));
            any = true;
        }
    }
    any.then_some(total)
}

/// A length of time in seconds, in the ways a device writes one: units in
/// words or letters (`8 weeks, 2 days`, `87 days 4 hours`, `3w2d4h17m9s`,
/// `21d 4h 2m 11.5s`), days and a clock (`63 days, 4:17:52`,
/// `41,02:11:07`), the line `uptime` prints (`10:00:00 up 6 days,  2:13,
/// 1 user, …`), or a bare number of seconds.
fn duration(text: &str) -> Option<u64> {
    let mut t = text.trim().to_ascii_lowercase();
    if let Some((_, rest)) = t.split_once(" up ") {
        t = rest.to_string();
    }
    for cut in ["user", "load average"] {
        if let Some(i) = t.find(cut) {
            t.truncate(i);
        }
    }
    if let Ok(n) = t.trim().parse::<f64>() {
        return (n >= 0.0).then_some(n as u64);
    }
    let mut total = 0f64;
    let mut any = false;
    // A number with no unit after it: days, where a clock follows.
    let mut bare: Option<f64> = None;
    let mut chars = t.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| !c.is_ascii_digit()) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let mut number = String::new();
        while let Some(c) = chars
            .peek()
            .copied()
            .filter(|c| c.is_ascii_digit() || matches!(c, '.' | ':'))
        {
            number.push(c);
            chars.next();
        }
        if number.contains(':') {
            let parts: Vec<f64> = number
                .split(':')
                .map(|p| p.parse::<f64>().unwrap_or(0.0).floor())
                .collect();
            total += match parts[..] {
                [h, m] => h * 3_600.0 + m * 60.0,
                [h, m, s] => h * 3_600.0 + m * 60.0 + s,
                _ => continue,
            };
            total += bare.take().unwrap_or(0.0) * 86_400.0;
            any = true;
            continue;
        }
        while chars.peek() == Some(&' ') {
            chars.next();
        }
        let mut unit = String::new();
        while let Some(c) = chars.peek().copied().filter(char::is_ascii_alphabetic) {
            unit.push(c);
            chars.next();
        }
        let Ok(n) = number.trim_end_matches('.').parse::<f64>() else {
            continue;
        };
        let seconds = match unit.as_str() {
            "y" | "yr" | "yrs" | "year" | "years" => 365.0 * 86_400.0,
            "w" | "wk" | "wks" | "week" | "weeks" => 7.0 * 86_400.0,
            "d" | "day" | "days" => 86_400.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3_600.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            "" => {
                bare = Some(n);
                continue;
            }
            _ => continue,
        };
        total += n * seconds;
        any = true;
    }
    any.then_some(total as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instance_is_one_tree_however_a_command_spells_it() {
        for (a, b) in [
            ("VLAN0010", "10"),
            ("VL10", "10"),
            ("MST0000", "0"),
            ("MST1", "1"),
            ("0", "0"),
            ("CIST", "cist"),
            ("br_default", "br_default"),
        ] {
            assert_eq!(instance_key(a), b, "{a}");
        }
    }

    #[test]
    fn a_link_s_state_is_read_in_each_platform_s_words() {
        for (admin, oper, want) in [
            // A status listing, in either column.
            ("connected", "", Some("connected")),
            ("notconnect", "", Some("notconnect")),
            ("disabled", "", Some("disabled")),
            ("err-disabled", "", Some("err-disabled")),
            ("", "connected", Some("connected")),
            ("", "disabled", Some("disabled")),
            ("", "sfpAbsent", Some("notconnect")),
            ("", "errDisable", Some("err-disabled")),
            // Administrative and operational state.
            ("up", "up", Some("connected")),
            ("up", "down", Some("notconnect")),
            ("administratively down", "down", Some("disabled")),
            ("admin down", "down", Some("disabled")),
            ("Enabled", "Up", Some("connected")),
            ("Shutdown", "", Some("disabled")),
            // The link alone.
            ("down", "", Some("notconnect")),
            ("", "Disable", Some("disabled")),
            ("", "active", Some("connected")),
            ("", "ready", Some("notconnect")),
            // Comware and VRP.
            ("", "UP", Some("connected")),
            ("", "UP(s)", Some("connected")),
            ("", "ADM", Some("disabled")),
            ("", "*down", Some("disabled")),
            ("", "^down", Some("notconnect")),
            // Enabled, and nothing said of the link.
            ("up", "", None),
            ("", "", None),
            ("u/u", "a]", None),
        ] {
            assert_eq!(link_state(admin, oper), want, "{admin:?} {oper:?}");
        }
    }

    fn row(columns: &[(&str, &str)], extra: Value) -> Row {
        Row {
            command: String::new(),
            columns: columns
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: extra.as_object().cloned().unwrap_or_default(),
            at: None,
        }
    }

    /// One status beside a port's name is the link's where the row
    /// describes the port, the line protocol beside it decides where it is
    /// kept, and a bare list of enabled interfaces says nothing of a link.
    #[test]
    fn a_lone_status_is_the_link_s_on_a_row_that_describes_the_port() {
        use serde_json::json;
        for (columns, extra, want) in [
            (
                vec![("name", "port1"), ("admin", "up"), ("speed", "1000")],
                json!({}),
                Some("connected"),
            ),
            (
                vec![("name", "3"), ("admin", "Up"), ("mode", "1000FDx")],
                json!({"enabled": "Yes"}),
                Some("connected"),
            ),
            (
                vec![("name", "4"), ("admin", "Down"), ("mode", "1000FDx")],
                json!({"enabled": "No"}),
                Some("disabled"),
            ),
            (
                vec![("name", "GigabitEthernet1/1"), ("admin", "up")],
                json!({"proto": "up"}),
                Some("connected"),
            ),
            (
                vec![("name", "GigabitEthernet1/2"), ("admin", "up")],
                json!({"proto": "down"}),
                Some("notconnect"),
            ),
            (vec![("name", "port2"), ("admin", "up")], json!({}), None),
            (
                vec![("name", "dmz"), ("admin", "down"), ("speed", "n/a")],
                json!({}),
                Some("notconnect"),
            ),
        ] {
            let r = row(&columns, extra);
            assert_eq!(row_state(&r), want, "{columns:?}");
        }
    }

    #[test]
    fn a_length_of_time_is_read_in_each_way_a_device_writes_one() {
        let day = 86_400;
        for (text, want) in [
            (
                "31 weeks, 2 days, 5 hours, 12 minutes",
                Some(31 * 7 * day + 2 * day + 5 * 3_600 + 12 * 60),
            ),
            (
                "86 days,  1 hours,  18 minutes",
                Some(86 * day + 3_600 + 18 * 60),
            ),
            ("87 days 4 hours", Some(87 * day + 4 * 3_600)),
            ("22 mins 11 secs", Some(22 * 60 + 11)),
            (
                "21d 4h 2m 11.512s",
                Some(21 * day + 4 * 3_600 + 2 * 60 + 11),
            ),
            ("3w2d4h17m9s", Some(23 * day + 4 * 3_600 + 17 * 60 + 9)),
            (
                "3 days, 4:02:10.110000",
                Some(3 * day + 4 * 3_600 + 2 * 60 + 10),
            ),
            (
                "63 days, 4:17:52",
                Some(63 * day + 4 * 3_600 + 17 * 60 + 52),
            ),
            ("41,02:11:07", Some(41 * day + 2 * 3_600 + 11 * 60 + 7)),
            (
                "10:00:00 up 6 days,  2:13,  1 user,  load average: 0.42, 0.40, 0.38",
                Some(6 * day + 2 * 3_600 + 13 * 60),
            ),
            (
                "09:12:44 up  3:02,  2 users,  load average: 0.04, 0.03, 0.00",
                Some(3 * 3_600 + 2 * 60),
            ),
            ("41 days", Some(41 * day)),
            ("1 day(s), 2 hour(s)", Some(day + 2 * 3_600)),
            ("284101", Some(284_101)),
            ("7488720.0", Some(7_488_720)),
            ("never", None),
            ("", None),
        ] {
            assert_eq!(duration(text), want, "{text:?}");
        }
    }

    #[test]
    fn a_bridge_s_mac_is_read_from_its_address_or_its_whole_id() {
        assert_eq!(
            bridge_mac("0200.0c11.0040").as_deref(),
            Some("02000c110040")
        );
        assert_eq!(
            bridge_mac("02a0-6201-0000").as_deref(),
            Some("02a062010000")
        );
        assert_eq!(
            bridge_mac("800002a062010000").as_deref(),
            Some("02a062010000")
        );
        assert_eq!(bridge_mac("32768"), None);
        assert_eq!(dotted("02a062010000"), "02a0.6201.0000");
    }
}
