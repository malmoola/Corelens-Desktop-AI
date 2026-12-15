//! Cables. Every CDP/LLDP row is one device's claim about one of its ports;
//! the same cable claimed from both ends is one link at 1.0, from one end at
//! 0.7, and each keeps the rows it came from. Then bundles: member cables of
//! a LAG fold into one logical link that lists them, and a bundle whose
//! members do not agree is a finding rather than a silent fold.

use std::collections::{BTreeMap, BTreeSet};

use crate::filters::dialects;
use crate::identity::{
    name_key, never_identifies, reached_on, serial_in_name, shown_name, stand_in_name, told_by,
    Heard, Identities, Told, UNNAMED,
};
use crate::ifname::{canonical, canonical_in, key, mac, parse, port_id, Dialect, PortId};
use crate::model::*;

/// Every name a collected device's port goes by, from its own interface
/// tables: its names in any spelling, its SNMP ifIndex, its MAC, and its
/// description where no other port has the same one. A neighbour's port ID
/// is looked up here rather than compared as a string.
/// Every name is also looked up by the far device's own naming rules
/// (`by_dkey`, the physical port's key under its OS), and every spelling
/// its OS is known to use is in `by_key`, so `XGE1/0/49` finds a Comware
/// switch's `Ten-GigabitEthernet1/0/49`.
struct Aliases {
    dialect: Dialect,
    by_dkey: BTreeMap<String, String>,
    by_key: BTreeMap<String, String>,
    by_ifindex: BTreeMap<u32, String>,
    by_mac: BTreeMap<String, String>,
    by_descr: BTreeMap<String, Option<String>>,
    /// The port's own LACP port number (`show lacp internal`), which its
    /// partner names it by.
    by_lacp: BTreeMap<u32, String>,
}

impl Aliases {
    fn new(dialect: Dialect) -> Aliases {
        Aliases {
            dialect,
            by_dkey: BTreeMap::new(),
            by_key: BTreeMap::new(),
            by_ifindex: BTreeMap::new(),
            by_mac: BTreeMap::new(),
            by_descr: BTreeMap::new(),
            by_lacp: BTreeMap::new(),
        }
    }
    fn named(&self, name: &str) -> Option<String> {
        self.by_dkey
            .get(&parse(self.dialect, name).physical_key())
            .or_else(|| self.by_key.get(&key(name)))
            .cloned()
    }
    fn described(&self, descr: &str) -> Option<String> {
        self.by_descr
            .get(&descr.trim().to_ascii_lowercase())
            .cloned()
            .flatten()
    }
}

/// The interface row's SNMP ifIndex, which parsers name differently (Junos
/// `snmp-index`, NX-OS `ifindex`).
fn ifindex_of(r: &Row) -> Option<u32> {
    ["snmp_index", "ifindex", "if_index", "snmp_ifindex", "ifmib"]
        .iter()
        .find_map(|k| r.extra.get(*k))
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .and_then(|v| v.trim().parse().ok())
}

/// node id → its ports' aliases, from each collected device's interface table.
fn aliases_of(devices: &[&DeviceIn], ids: &Identities) -> BTreeMap<String, Aliases> {
    let mut out: BTreeMap<String, Aliases> = BTreeMap::new();
    for d in devices {
        let Some(node) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        let dialect = Dialect::of(d.os.as_deref());
        let a = out
            .entry(node.clone())
            .or_insert_with(|| Aliases::new(dialect));
        // The device's own names first; then a logical interface's
        // physical port and every other spelling, where no name took it.
        let names: Vec<String> = d
            .rows("interface")
            .iter()
            .filter_map(|r| r.get("name").map(|n| canonical_in(dialect, n)))
            .collect();
        for name in &names {
            let p = parse(dialect, name);
            if p.sub.is_none() {
                a.by_dkey
                    .entry(p.physical_key())
                    .or_insert_with(|| name.clone());
            }
        }
        for name in &names {
            let p = parse(dialect, name);
            a.by_dkey
                .entry(p.physical_key())
                .or_insert_with(|| name.clone());
        }
        for name in &names {
            a.by_key.entry(key(name)).or_insert_with(|| name.clone());
        }
        for name in &names {
            for f in parse(dialect, name).forms() {
                a.by_key.entry(key(&f)).or_insert_with(|| name.clone());
            }
        }
        for r in d.rows("interface") {
            let Some(name) = r.get("name").map(|n| canonical_in(dialect, n)) else {
                continue;
            };
            if let Some(m) = r.get("mac").and_then(mac) {
                a.by_mac.entry(m).or_insert_with(|| name.clone());
            }
            if let Some(i) = ifindex_of(r) {
                a.by_ifindex.entry(i).or_insert_with(|| name.clone());
            }
            if let Some(n) = r
                .extra
                .get("lacp_port_number")
                .and_then(|v| v.as_str())
                .and_then(lacp_number)
            {
                a.by_lacp.entry(n).or_insert_with(|| name.clone());
            }
            if let Some(descr) = r.get("descr").map(|t| t.trim().to_ascii_lowercase()) {
                // Two ports with one description name neither.
                let slot = a
                    .by_descr
                    .entry(descr)
                    .or_insert_with(|| Some(name.clone()));
                if slot.as_deref().is_some_and(|n| key(n) != key(&name)) {
                    *slot = None;
                }
            }
        }
    }
    out
}

/// Each collected node's ports, so a name from elsewhere (a description,
/// a link typed by hand) is looked up by that device's own naming rules.
pub(crate) struct Ports(BTreeMap<String, Aliases>);

impl Ports {
    pub(crate) fn of(devices: &[&DeviceIn], ids: &Identities) -> Ports {
        Ports(aliases_of(devices, ids))
    }
    /// The node's port that `name` spells, in its own long form; `None`
    /// when the node has no such port or no interface table.
    pub(crate) fn find(&self, node: &str, name: &str) -> Option<String> {
        self.0.get(node).and_then(|a| a.named(name))
    }
    /// The node's one port that carries this description.
    pub(crate) fn described(&self, node: &str, descr: &str) -> Option<String> {
        self.0.get(node).and_then(|a| a.described(descr))
    }
    /// Whether the node's interfaces were read.
    pub(crate) fn known(&self, node: &str) -> bool {
        self.0.get(node).is_some_and(|a| !a.by_key.is_empty())
    }
    /// A port as one of the node's own tables prints it, in the name its
    /// interface table has for it: a forwarding table's `XGE1/0/49` is the
    /// `Ten-GigabitEthernet1/0/49` a neighbour was heard on. A name that
    /// is none of the node's ports is kept, in its long form.
    pub(crate) fn spelled(&self, node: &str, name: &str) -> String {
        self.find_or_take(node, name)
            .unwrap_or_else(|| canonical(name))
    }
    /// The node's port `name` spells; where its interfaces were not read,
    /// the name as its OS writes it in full.
    pub(crate) fn find_or_take(&self, node: &str, name: &str) -> Option<String> {
        match self.0.get(node) {
            Some(a) if !a.by_key.is_empty() => a.named(name),
            Some(a) => Some(canonical_in(a.dialect, name)),
            None => Some(crate::ifname::canonical(name)),
        }
    }
}

/// An LACP port number as printed: `0x118` or `280`.
fn lacp_number(s: &str) -> Option<u32> {
    let t = s.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// LACP system ID → the collected node that reports it as its own.
fn lacp_owners(devices: &[&DeviceIn], ids: &Identities) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for d in devices {
        let Some(node) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        for r in d.rows("device") {
            if let Some(m) = r
                .extra
                .get("lacp_system_id")
                .and_then(|v| v.as_str())
                .and_then(mac)
            {
                out.entry(m).or_insert_with(|| node.clone());
            }
        }
    }
    out
}

/// A description that could be a port's name: one word with a number in it.
fn looks_like_a_port(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && !t.contains(char::is_whitespace) && t.chars().any(|c| c.is_ascii_digit())
}

/// The far port a neighbour row names, looked up in the far device's own
/// interfaces when it was collected. An ifIndex (Junos's default) or a MAC
/// (lldpd's) names a port only through that table; a description is a
/// port's name only when it is one of the far device's names or reads like
/// one, never free text.
fn far_port(
    aliases: Option<&Aliases>,
    dialect: Dialect,
    raw_id: &str,
    descr: Option<&str>,
) -> Option<String> {
    let from_descr = || {
        descr.and_then(|d| {
            aliases
                .and_then(|a| a.named(d).or_else(|| a.described(d)))
                .or_else(|| looks_like_a_port(d).then(|| canonical_in(dialect, d)))
        })
    };
    match port_id(raw_id) {
        // A UniFi switch sends the bare word `Port` as every port's ID and
        // the port's own name (`Port 2`) as its description: the
        // description is the port there.
        PortId::Name(n) if n.eq_ignore_ascii_case("port") && descr.is_some() => {
            let d = descr.unwrap_or_default();
            Some(
                aliases
                    .and_then(|a| a.named(d).or_else(|| a.described(d)))
                    .unwrap_or_else(|| canonical_in(dialect, d)),
            )
        }
        PortId::Name(n) => Some(
            aliases
                .and_then(|a| a.named(&n))
                .unwrap_or_else(|| canonical_in(dialect, &n)),
        ),
        PortId::Mac(m) => aliases
            .and_then(|a| a.by_mac.get(&m).cloned())
            .or_else(from_descr),
        // AOS-S and FortiSwitch name a port by its number, which reads like an
        // ifIndex: the number is tried as a name too.
        PortId::IfIndex(i) => aliases
            .and_then(|a| {
                a.by_ifindex
                    .get(&i)
                    .cloned()
                    .or_else(|| a.named(&i.to_string()))
            })
            .or_else(from_descr)
            .or_else(|| descr.is_none().then(|| i.to_string())),
        PortId::Empty => from_descr(),
    }
}

struct Claim {
    from: String,
    from_port: String,
    to: String,
    to_port: Option<String>,
    kind: LinkKind,
    /// The capabilities the row gives its far end, each a word in lower case.
    caps: Vec<String>,
    evidence: Evidence,
}

/// A row's capabilities as words: `B,R`, `Bridge, Router` and CDP's
/// `Switch IGMP` alike.
fn capability_words(r: &Row) -> Vec<String> {
    r.get("rem_caps")
        .unwrap_or("")
        .split([',', ' ', ';'])
        .map(|c| c.trim().to_ascii_lowercase())
        .filter(|c| !c.is_empty())
        .collect()
}

/// A neighbour row that is a controller's own statement about a device
/// it administers, not an advertisement heard on a port: a FortiGate's
/// managed switch, a controller's list of what it runs.
fn controller_said(proto: &str) -> bool {
    matches!(proto, "fortilink" | "api")
}

pub fn neighbor_links(devices: &[&DeviceIn], graph: &mut Graph, ids: &mut Identities) {
    let aliases = aliases_of(devices, ids);
    let dialect = dialects(devices, ids);
    let lacp = lacp_owners(devices, ids);
    let heard = Heard::gather(devices);
    let mut claims: Vec<Claim> = Vec::new();
    let mut findings: Vec<Finding> = Vec::new();
    let mut heard_self: BTreeSet<(String, String)> = BTreeSet::new();
    let mut mac_named: BTreeSet<String> = BTreeSet::new();
    // (placeholder, its own port's MAC), as LLDP port IDs gave them.
    let mut port_macs: BTreeSet<(String, String)> = BTreeSet::new();
    let reached = reached_on(devices);
    for d in devices {
        let Some(from) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        let near_dialect = dialect.get(&from).copied().unwrap_or(Dialect::Other);
        for (index, r) in d.rows("neighbor").iter().enumerate() {
            let proto = r.get("proto").unwrap_or("lldp");
            // What the row says of its far end, and what it leaves out as
            // the device's other rows about that neighbour, and then the
            // run's other rows about that box, give it.
            let own = told_by(r, &reached);
            let told = heard.told(&d.device_id, index, own.clone());
            // A controller names a device it administers and no port of
            // that device: a relation, whatever interface of its own the
            // management runs over. FortiLink's interface is a logical
            // one, the same whichever port, switch or routed path it
            // runs over, so it is the port of no cable either.
            let no_far_port = r.get("rem_port_id").is_none() && r.get("rem_port_descr").is_none();
            if controller_said(proto)
                && no_far_port
                && (proto == "fortilink" || r.get("local_if").is_none())
            {
                administered(graph, ids, &heard, d, &from, r, &told);
                continue;
            }
            let Some(local) = r.get("local_if") else {
                continue;
            };
            // The near port in the device's own spelling, by its OS's rules.
            let local_port = aliases
                .get(&from)
                .and_then(|a| a.named(local))
                .unwrap_or_else(|| canonical_in(near_dialect, local));
            // A system name that is a MAC (lldpd with no host name) names a
            // box only through that MAC, never as a name.
            let name_mac = r.get("rem_sysname").and_then(mac);
            let name = told.name.as_deref();
            let serial = name.and_then(serial_in_name);
            let chassis = r.get("rem_chassis_id");
            // An LACP partner is a system ID and a port number: the switch
            // that reports that ID (or has that MAC), and its member with that
            // number. A partner nobody collected is no node of its own.
            if proto == "lacp" {
                let Some(to) = chassis
                    .and_then(mac)
                    .and_then(|m| lacp.get(&m).cloned())
                    .or_else(|| ids.find(chassis, None, None, None))
                else {
                    continue;
                };
                if to == from {
                    continue;
                }
                let raw = r.get("rem_port_id").unwrap_or("");
                claims.push(Claim {
                    from: from.clone(),
                    from_port: local_port.clone(),
                    to: to.clone(),
                    to_port: lacp_number(raw)
                        .and_then(|n| aliases.get(&to).and_then(|a| a.by_lacp.get(&n).cloned())),
                    kind: LinkKind::Lacp,
                    caps: Vec::new(),
                    evidence: Evidence {
                        device: d.device_id.clone(),
                        command: r.command.clone(),
                        note: format!(
                            "LACP says {local}'s partner is system {} port {raw}",
                            chassis.unwrap_or("")
                        ),
                    },
                });
                continue;
            }
            let found = ids
                .find(
                    told.chassis.as_deref(),
                    told.ip.as_deref(),
                    name,
                    serial.as_deref(),
                )
                .or_else(|| {
                    name_mac
                        .as_deref()
                        .and_then(|m| ids.find(Some(m), None, None, None))
                });
            let to = match found {
                Some(t) => {
                    learn(graph, ids, &heard, &t, r, &told);
                    t
                }
                None if name_mac.is_some() => {
                    let m = r.get("rem_sysname").unwrap_or("");
                    if mac_named.insert(name_mac.clone().unwrap_or_default()) {
                        findings.push(Finding {
                            kind: "neighbor_named_by_mac".into(),
                            note: format!("{} hears a neighbour on {local_port} named only by the MAC {m}, which no device here has: not drawn", graph.node(&from).map(|n| n.name.as_str()).unwrap_or("")),
                            nodes: vec![from.clone()],
                        });
                    }
                    continue;
                }
                None => placeholder(graph, ids, r, &told, serial),
            };
            if to == from {
                // A box that hears itself: two of its own ports cabled
                // together, a loop through something else, or a stack cable.
                if heard_self.insert((from.clone(), key(&local_port))) {
                    findings.push(Finding {
                        kind: "neighbor_is_self".into(),
                        note: format!(
                            "{} hears itself on {local_port}{}: two of its own ports are joined, directly or through a loop",
                            graph.node(&from).map(|n| n.name.as_str()).unwrap_or(""),
                            r.get("rem_port_id").map(|p| format!(" from its {p}")).unwrap_or_default()
                        ),
                        nodes: vec![from.clone()],
                    });
                }
                continue;
            }
            // The far port's own MAC is the far box's, never a host behind it.
            if let PortId::Mac(m) = port_id(r.get("rem_port_id").unwrap_or("")) {
                port_macs.insert((to.clone(), m));
            }
            let far_dialect = dialect.get(&to).copied().unwrap_or_else(|| {
                r.get("rem_platform")
                    .map(Dialect::from_platform)
                    .unwrap_or(Dialect::Other)
            });
            let to_port = far_port(
                aliases.get(&to),
                far_dialect,
                r.get("rem_port_id").unwrap_or(""),
                r.get("rem_port_descr"),
            );
            let kind = match proto {
                "cdp" => LinkKind::Cdp,
                p if controller_said(p) => LinkKind::Api,
                _ => LinkKind::Lldp,
            };
            claims.push(Claim {
                from: from.clone(),
                from_port: local_port.clone(),
                to,
                to_port: to_port.clone(),
                kind,
                caps: capability_words(r),
                evidence: Evidence {
                    device: d.device_id.clone(),
                    command: r.command.clone(),
                    note: format!(
                        "{} says {} on {} is {}{}",
                        proto.to_uppercase(),
                        r.get("rem_sysname").unwrap_or("a neighbour"),
                        local,
                        r.get("rem_port_id").unwrap_or("an unnamed port"),
                        own.ip
                            .as_deref()
                            .map(|i| format!(" ({i})"))
                            .unwrap_or_default()
                    ),
                },
            });
        }
    }
    // After every row has found its node, so that a port's MAC decides
    // nothing about which node a row means.
    for (id, m) in port_macs {
        if let Some(n) = graph.nodes.iter_mut().find(|n| n.id == id) {
            ids.note_port_mac(n, &m);
        }
    }
    let claims = lldp_before_cdp(claims, graph, &mut findings);
    let claims = shared_segments(claims, graph, &mut findings);
    graph.findings.extend(findings);
    // One link per cable: keyed by both ends, whichever end spoke.
    let mut by_key: BTreeMap<(String, String, String, String), usize> = BTreeMap::new();
    let mut links: Vec<Link> = Vec::new();
    let mut spoke: Vec<BTreeSet<String>> = Vec::new();
    for c in claims {
        let near = (c.from.clone(), key(&c.from_port));
        let far_port_key = c.to_port.as_deref().map(key);
        // A claim whose far port is unknown matches the reverse claim on the
        // near port, if the other end spoke about it.
        // A link already made from the other end whose end on this
        // side is this claim's near port, or unknown, and whose far end is
        // this claim's far port, or unknown — one cable, whichever end spoke first.
        let fits = |end: &End, node: &str, port: &Option<String>| {
            end.node == node
                && (end.port.is_none()
                    || port
                        .as_ref()
                        .map(|p| end.port.as_deref().map(key) == Some(p.clone()))
                        .unwrap_or(true))
        };
        let half_known = |links: &[Link]| {
            links.iter().position(|l| {
                (fits(&l.a, &c.from, &Some(near.1.clone())) && fits(&l.b, &c.to, &far_port_key))
                    || (fits(&l.b, &c.from, &Some(near.1.clone()))
                        && fits(&l.a, &c.to, &far_port_key))
            })
        };
        let existing = match &far_port_key {
            Some(fk) => {
                let (a, b) = order(near.clone(), (c.to.clone(), fk.clone()));
                by_key
                    .get(&(a.0, a.1, b.0, b.1))
                    .copied()
                    .or_else(|| half_known(&links))
            }
            None => half_known(&links),
        };
        match existing {
            Some(i) => {
                let l = &mut links[i];
                spoke[i].insert(c.from.clone());
                if spoke[i].len() > 1 {
                    l.both_directions = true;
                    l.confidence = 1.0;
                }
                // Fill a port the first claim did not know, at either end.
                for end in [&mut l.a, &mut l.b] {
                    if end.port.is_none() {
                        if end.node == c.to {
                            end.port = c.to_port.clone();
                        } else if end.node == c.from {
                            end.port = Some(c.from_port.clone());
                        }
                    }
                }
                if let Some(fk) = &far_port_key {
                    let (a, b) = order(near.clone(), (c.to.clone(), fk.clone()));
                    by_key.entry((a.0, a.1, b.0, b.1)).or_insert(i);
                }
                l.evidence.push(c.evidence);
            }
            None => {
                let link = Link {
                    a: End {
                        node: c.from.clone(),
                        port: Some(c.from_port.clone()),
                    },
                    b: End {
                        node: c.to.clone(),
                        port: c.to_port.clone(),
                    },
                    kind: c.kind,
                    confidence: 0.7,
                    both_directions: false,
                    bundle: None,
                    evidence: vec![c.evidence],
                };
                let i = links.len();
                if let Some(fk) = far_port_key {
                    let (a, b) = order(near, (c.to.clone(), fk));
                    by_key.insert((a.0, a.1, b.0, b.1), i);
                }
                links.push(link);
                spoke.push([c.from].into_iter().collect());
            }
        }
    }
    graph.links.extend(links);
}

fn node_name(graph: &Graph, id: &str) -> String {
    graph
        .node(id)
        .map(|n| n.name.clone())
        .unwrap_or_else(|| id.to_string())
}

/// The box a node is, for telling how many a port hears: a collected
/// device and a placeholder its neighbour drew under the same name are one
/// box seen twice, not two behind a hub.
fn box_of(graph: &Graph, id: &str) -> String {
    let n = name_key(&node_name(graph, id));
    if n.is_empty() {
        id.to_string()
    } else {
        n
    }
}

/// Within one port, LLDP before CDP. LLDP is never forwarded by a bridge,
/// so the device it names on a port is the one at the cable's other end;
/// CDP is flooded by any switch that does not speak it. A CDP claim on
/// that port about another device was heard through the LLDP neighbour,
/// and one about the same device that names another of its ports is a
/// disagreement: both are dropped and reported, LLDP's claim stands.
///
/// Heard through it only where the evidence is whole, as a crawl judges
/// it: the LLDP neighbour was not itself heard over CDP on that port (a
/// box that speaks CDP does not pass another's on), and where its row
/// gives capabilities a bridge is among them (a router or a host passes
/// nothing on). Otherwise the CDP claim stands beside LLDP's, and a port
/// that hears two boxes is a shared segment.
fn lldp_before_cdp(claims: Vec<Claim>, graph: &Graph, findings: &mut Vec<Finding>) -> Vec<Claim> {
    // near port → far device → far ports LLDP names there
    type Heard = BTreeMap<(String, String), BTreeMap<String, BTreeSet<Option<String>>>>;
    let mut lldp: Heard = BTreeMap::new();
    // (near port, far box) of every CDP claim, and of every LLDP claim
    // whose row gives capabilities with no bridge among them.
    let mut by_cdp: BTreeSet<((String, String), String)> = BTreeSet::new();
    let mut said_caps: BTreeMap<((String, String), String), bool> = BTreeMap::new();
    for c in &claims {
        let near = (c.from.clone(), key(&c.from_port));
        match c.kind {
            LinkKind::Cdp => {
                by_cdp.insert((near, box_of(graph, &c.to)));
            }
            LinkKind::Lldp if !c.caps.is_empty() => {
                let bridges = c.caps.iter().any(|w| w == "b" || w == "bridge");
                *said_caps.entry((near, c.to.clone())).or_default() |= bridges;
            }
            _ => {}
        }
    }
    for c in claims.iter().filter(|c| c.kind == LinkKind::Lldp) {
        lldp.entry((c.from.clone(), key(&c.from_port)))
            .or_default()
            .entry(c.to.clone())
            .or_default()
            .insert(c.to_port.as_deref().map(key));
    }
    let mut reported: BTreeSet<(String, String, &'static str)> = BTreeSet::new();
    let mut kept = Vec::new();
    for c in claims {
        let near = (c.from.clone(), key(&c.from_port));
        let Some(heard) = lldp.get(&near).filter(|_| c.kind == LinkKind::Cdp) else {
            kept.push(c);
            continue;
        };
        let lldp_names = || {
            heard
                .keys()
                .map(|t| node_name(graph, t))
                .collect::<Vec<_>>()
                .join(" and ")
        };
        let same = heard
            .keys()
            .find(|t| box_of(graph, t) == box_of(graph, &c.to));
        match same.and_then(|t| heard.get(t)) {
            None => {
                let passes_cdp_on = |t: &String| {
                    !by_cdp.contains(&(near.clone(), box_of(graph, t)))
                        && said_caps.get(&(near.clone(), t.clone())) != Some(&false)
                };
                if !heard.keys().any(passes_cdp_on) {
                    kept.push(c);
                    continue;
                }
                if reported.insert((near.0.clone(), near.1.clone(), "through")) {
                    findings.push(Finding {
                        kind: "cdp_through_switch".into(),
                        note: format!("CDP on {} {} names {}, but LLDP there names {}: {} is heard through it, not cabled here", node_name(graph, &c.from), c.from_port, node_name(graph, &c.to), lldp_names(), node_name(graph, &c.to)),
                        nodes: vec![c.from.clone(), c.to.clone()],
                    });
                }
            }
            Some(ports) => {
                let cdp_port = c.to_port.as_deref().map(key);
                let differs =
                    cdp_port.is_some() && ports.iter().all(|p| p.is_some() && *p != cdp_port);
                if !differs {
                    kept.push(c);
                    continue;
                }
                if reported.insert((near.0.clone(), near.1.clone(), "disagree")) {
                    let lldp_port = ports.iter().flatten().next().cloned().unwrap_or_default();
                    findings.push(Finding {
                        kind: "sources_disagree".into(),
                        note: format!(
                            "On {} {}, CDP names {} {} and LLDP names its {}; LLDP's is taken",
                            node_name(graph, &c.from),
                            c.from_port,
                            node_name(graph, &c.to),
                            c.to_port.as_deref().unwrap_or(""),
                            lldp_port
                        ),
                        nodes: vec![c.from.clone(), c.to.clone()],
                    });
                }
            }
        }
    }
    kept
}

/// A port on which CDP or LLDP names two or more devices is not cabled to
/// any of them: something between them passes the protocol on, a hub or a
/// switch that floods it. Every port of that segment — the ports that hear
/// several, and the ports they name or are named by — joins one unknown
/// switch, and nothing is drawn between the devices themselves.
fn shared_segments(
    claims: Vec<Claim>,
    graph: &mut Graph,
    findings: &mut Vec<Finding>,
) -> Vec<Claim> {
    type PortAt = (String, String);
    let spoken = |c: &Claim| matches!(c.kind, LinkKind::Cdp | LinkKind::Lldp);
    let mut targets: BTreeMap<PortAt, BTreeSet<String>> = BTreeMap::new();
    for c in claims.iter().filter(|c| spoken(c)) {
        targets
            .entry((c.from.clone(), key(&c.from_port)))
            .or_default()
            .insert(box_of(graph, &c.to));
    }
    let mut in_segment: BTreeSet<PortAt> = targets
        .iter()
        .filter(|(_, t)| t.len() > 1)
        .map(|(e, _)| e.clone())
        .collect();
    if in_segment.is_empty() {
        return claims;
    }
    // Union-find over ports.
    let mut parent: BTreeMap<PortAt, PortAt> = BTreeMap::new();
    fn root(parent: &BTreeMap<PortAt, PortAt>, e: &PortAt) -> PortAt {
        let mut e = e.clone();
        while let Some(p) = parent.get(&e).filter(|p| **p != e) {
            e = p.clone();
        }
        e
    }
    let mut absorbed = vec![false; claims.len()];
    loop {
        let mut changed = false;
        for (i, c) in claims.iter().enumerate() {
            if absorbed[i] || !spoken(c) {
                continue;
            }
            let near = (c.from.clone(), key(&c.from_port));
            let far = c.to_port.as_deref().map(|p| (c.to.clone(), key(p)));
            if !in_segment.contains(&near) && !far.as_ref().is_some_and(|f| in_segment.contains(f))
            {
                continue;
            }
            absorbed[i] = true;
            changed = true;
            in_segment.insert(near.clone());
            if let Some(f) = far {
                in_segment.insert(f.clone());
                let (a, b) = (root(&parent, &near), root(&parent, &f));
                if a != b {
                    parent.insert(b, a);
                }
            }
        }
        if !changed {
            break;
        }
    }
    // segment root → (node, port key or none) → (the port as written, evidence, protocols)
    type Ends =
        BTreeMap<(String, Option<String>), (Option<String>, Vec<Evidence>, BTreeSet<LinkKind>)>;
    let mut segments: BTreeMap<PortAt, Ends> = BTreeMap::new();
    let mut kept = Vec::new();
    for (c, gone) in claims.into_iter().zip(absorbed) {
        if !gone {
            kept.push(c);
            continue;
        }
        let near = (c.from.clone(), key(&c.from_port));
        let ends = segments.entry(root(&parent, &near)).or_default();
        let e = ends
            .entry((c.from.clone(), Some(near.1.clone())))
            .or_insert_with(|| (Some(c.from_port.clone()), Vec::new(), BTreeSet::new()));
        e.1.push(c.evidence);
        e.2.insert(c.kind);
        let far = (c.to.clone(), c.to_port.as_deref().map(key));
        ends.entry(far)
            .or_insert_with(|| (c.to_port.clone(), Vec::new(), BTreeSet::new()))
            .2
            .insert(c.kind);
    }
    for ends in segments.values_mut() {
        // A device whose port on the segment is known needs no end of unknown port.
        let known: BTreeSet<String> = ends
            .keys()
            .filter(|(_, p)| p.is_some())
            .map(|(n, _)| n.clone())
            .collect();
        ends.retain(|(n, p), _| p.is_some() || !known.contains(n));
    }
    for ends in segments.into_values() {
        let collected = |n: &String| graph.node(n).is_some_and(|x| x.kind == NodeKind::Collected);
        let Some(((first, _), (first_port, _, _))) = ends
            .iter()
            .filter(|((n, _), _)| collected(n))
            .min_by_key(|((n, p), _)| (node_name(graph, n), p.clone()))
            .or_else(|| ends.iter().next())
        else {
            continue;
        };
        let first_name = node_name(graph, first);
        let first_port = first_port.clone().unwrap_or_default();
        let id = format!(
            "u-seg-{}-{}",
            first.trim_start_matches("n-"),
            key(&first_port)
        );
        let lldp = ends.values().any(|(_, _, k)| k.contains(&LinkKind::Lldp));
        let members: Vec<String> = ends
            .iter()
            .map(|((n, _), (p, _, _))| {
                format!("{} {}", node_name(graph, n), p.as_deref().unwrap_or(""))
                    .trim()
                    .to_string()
            })
            .collect();
        findings.push(Finding {
            kind: if lldp { "lldp_flooding_suspected" } else { "cdp_through_switch" }.into(),
            note: format!(
                "{} {} hear{} one another through one port each: something between them that passes {} on (a hub or an unmanaged switch) joins {}; drawn as one shared segment",
                ends.len(),
                if ends.len() == 1 { "device" } else { "devices" },
                if ends.len() == 1 { "s" } else { "" },
                if lldp { "LLDP" } else { "CDP" },
                members.join(", ")
            ),
            nodes: ends.keys().map(|(n, _)| n.clone()).chain(std::iter::once(id.clone())).collect(),
        });
        if !graph.nodes.iter().any(|n| n.id == id) {
            graph.nodes.push(Node {
                id: id.clone(),
                name: format!("Unmanaged switch on {first_name} {first_port}"),
                kind: NodeKind::UnknownSwitch,
                os: None,
                role: Some("switch".into()),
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
            });
        }
        for ((n, _), (port, evidence, kinds)) in ends {
            graph.links.push(Link {
                a: End { node: n, port },
                b: End {
                    node: id.clone(),
                    port: None,
                },
                kind: if kinds.contains(&LinkKind::Lldp) {
                    LinkKind::Lldp
                } else {
                    LinkKind::Cdp
                },
                confidence: 0.7,
                both_directions: false,
                bundle: None,
                evidence,
            });
        }
    }
    kept
}

fn order(a: (String, String), b: (String, String)) -> ((String, String), (String, String)) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// What a row adds to the node it was matched to. A collected box that
/// names no MAC of its own, matched by its name, takes the chassis the row
/// gives where the rows agree that name and that chassis are one box, so
/// its MAC in a forwarding table is known for its own. A placeholder known
/// by a MAC or an address takes the name, a placeholder matched by its
/// address or name takes the chassis, and each what else it lacked.
fn learn(graph: &mut Graph, ids: &mut Identities, heard: &Heard, to: &str, r: &Row, told: &Told) {
    let Some(n) = graph.nodes.iter_mut().find(|n| n.id == to) else {
        return;
    };
    match n.kind {
        NodeKind::Collected => {
            let (Some(m), Some(name)) = (&told.chassis, &told.name) else {
                return;
            };
            if n.macs.is_empty()
                && name_key(name) == name_key(&n.name)
                && ids.by_mac(m).is_none()
                && !never_identifies(m)
                && heard.one_box(name, m)
            {
                n.macs.insert(m.clone());
                let known = n.clone();
                ids.index(&known);
                ids.note_chassis(to, &known.macs);
            }
        }
        NodeKind::Neighbor => {
            if let Some(name) = told.name.as_deref().filter(|_| stand_in_name(&n.name)) {
                ids.rename(n, name);
            }
            if let Some(m) = told
                .chassis
                .as_ref()
                .filter(|m| ids.by_mac(m).is_none() && !never_identifies(m))
            {
                n.macs.insert(m.clone());
                let known = n.clone();
                ids.index(&known);
            }
            if n.platform.is_none() {
                if let Some(p) = r.get("rem_platform") {
                    let (model, version) = model_and_version(p);
                    n.platform = Some(p.to_string());
                    n.model = n.model.take().or(Some(model));
                    n.version = n.version.take().or(version);
                }
            }
            if n.capabilities.is_empty() {
                n.capabilities = r.list("rem_caps");
            }
            if n.mgmt_ip.is_none() && n.addresses.is_empty() {
                if let Some(ip) = told.ip.as_deref().filter(|ip| ids.by_ip(ip).is_none()) {
                    n.mgmt_ip = Some(ip.to_string());
                    n.addresses.push((ip.to_string(), None, None, true));
                    let known = n.clone();
                    ids.index(&known);
                }
            }
        }
        NodeKind::UnknownSwitch | NodeKind::WayOut => {}
    }
}

/// A device a controller administers and names no port of: the node it
/// is, or a placeholder, and the relation between the two, kept apart
/// from the cables. A FortiGate lists a managed switch by its switch ID,
/// which is the switch's serial unless someone renamed it, so the ID is
/// tried as a serial too: the same switch collected on its own address is
/// one node.
fn administered(
    graph: &mut Graph,
    ids: &mut Identities,
    heard: &Heard,
    d: &DeviceIn,
    from: &str,
    r: &Row,
    told: &Told,
) {
    let name = told.name.as_deref();
    if name.is_none() && told.ip.is_none() && told.chassis.is_none() {
        return;
    }
    let serial = r
        .extra
        .get("serial")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| name.and_then(serial_in_name));
    let found = ids
        .find(
            told.chassis.as_deref(),
            told.ip.as_deref(),
            name,
            serial.as_deref(),
        )
        .or_else(|| name.and_then(|n| ids.find(None, None, None, Some(n))));
    let to = match found {
        Some(t) => {
            learn(graph, ids, heard, &t, r, told);
            t
        }
        None => placeholder(graph, ids, r, told, serial),
    };
    if to == from {
        return;
    }
    let fortilink = r.get("proto") == Some("fortilink");
    if fortilink {
        // What a FortiGate manages over FortiLink is a switch.
        if let Some(n) = graph
            .nodes
            .iter_mut()
            .find(|n| n.id == to && n.kind == NodeKind::Neighbor && n.role.is_none())
        {
            n.role = Some("switch".into());
        }
    }
    let via = r.get("local_if").map(str::to_string);
    let evidence = Evidence {
        device: d.device_id.clone(),
        command: r.command.clone(),
        note: format!(
            "{} lists {} as a device it manages{}; it names no port, so this is not a cable",
            node_name(graph, from),
            node_name(graph, &to),
            via.as_deref()
                .map(|i| format!(" over {i}"))
                .unwrap_or_default()
        ),
    };
    note_managed(
        graph,
        from,
        &to,
        if fortilink { "fortilink" } else { "controller" },
        via,
        evidence,
    );
}

/// One relation per controller and device, with every row that says so.
pub(crate) fn note_managed(
    graph: &mut Graph,
    controller: &str,
    node: &str,
    kind: &str,
    via: Option<String>,
    evidence: Evidence,
) {
    match graph
        .managed
        .iter_mut()
        .find(|m| m.controller == controller && m.node == node)
    {
        Some(m) => {
            m.via = m.via.take().or(via);
            m.evidence.push(evidence);
        }
        None => graph.managed.push(Managed {
            controller: controller.to_string(),
            node: node.to_string(),
            kind: kind.to_string(),
            via,
            evidence: vec![evidence],
        }),
    }
}

/// A system description as a model and, where it says one, a version.
/// `FortiSwitch-124F v7.4.3,build0830,240305 (GA)` is one word and a
/// version: a `FortiSwitch-124F` on `v7.4.3,build0830,240305 (GA)`. An IOS
/// banner, `Cisco IOS Software, C3560CX Software (...), Version 15.2(7)E4,
/// RELEASE SOFTWARE (fc2)`, gives its version in a clause of its own, and
/// what stands before that clause is what it is; a description cut off
/// inside the word (`..., V`, as a controller that keeps a fixed length
/// relays it) ends before that clause too, with no version. Such a banner
/// names its model in a clause of its own, the word before `Software
/// (<image>)`: `C3560CX`, and that word is the model, with the version
/// clause or without it. Anything else, a CDP platform among it, is left
/// whole.
pub(crate) fn model_and_version(descr: &str) -> (String, Option<String>) {
    let (text, version) = described(descr);
    (model_in_banner(&text).unwrap_or(text), version)
}

/// The model a software banner names: in `Cisco IOS Software, C2960CX
/// Software (C2960CX-UNIVERSALK9-M)`, the word that stands alone before
/// `Software` in a clause of its own. A model has a number in it and is
/// longer than three characters, which is what tells it from the
/// software's name (`IOS-XE Software`, `Catalyst L3 Switch Software`): the
/// rule a crawl reads a `show version` banner by. A text with no such
/// clause names none.
fn model_in_banner(text: &str) -> Option<String> {
    text.split(',').map(str::trim).find_map(|clause| {
        let (word, rest) = clause.split_once(' ')?;
        let rest = rest.trim_start();
        let is_software = rest == "Software" || rest.starts_with("Software (");
        (is_software && word.len() > 3 && word.chars().any(|c| c.is_ascii_digit()))
            .then(|| word.to_string())
    })
}

/// A description's text and, where it says one, its version: see
/// [`model_and_version`].
fn described(descr: &str) -> (String, Option<String>) {
    let t = descr.trim();
    if let Some((word, rest)) = t.split_once(char::is_whitespace) {
        let rest = rest.trim();
        let number = rest.strip_prefix(['v', 'V']).unwrap_or(rest);
        let first = number.split([' ', ',']).next().unwrap_or("");
        if first.starts_with(|c: char| c.is_ascii_digit()) && first.contains('.') {
            return (
                word.trim_end_matches([',', ';']).to_string(),
                Some(rest.to_string()),
            );
        }
    }
    let clauses: Vec<&str> = t.split(',').collect();
    for (i, clause) in clauses.iter().enumerate().skip(1) {
        let version = clause
            .trim()
            .strip_prefix("Version ")
            .map(|v| v.split_whitespace().next().unwrap_or(""))
            .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()));
        if let Some(v) = version {
            return (
                clauses[..i].join(",").trim().to_string(),
                Some(v.to_string()),
            );
        }
        let cut_off = i + 1 == clauses.len()
            && !clause.trim().is_empty()
            && "Version".starts_with(clause.trim());
        if cut_off {
            return (clauses[..i].join(",").trim().to_string(), None);
        }
    }
    (t.to_string(), None)
}

/// A neighbour nobody collected: drawn from what its neighbour said of it.
fn placeholder(
    graph: &mut Graph,
    ids: &mut Identities,
    r: &Row,
    told: &Told,
    serial: Option<String>,
) -> String {
    let (name, ip) = (told.name.as_deref(), told.ip.as_deref());
    // With no name and no address, the chassis as the device wrote it.
    let label = name
        .map(shown_name)
        .or_else(|| ip.map(str::to_string))
        .or_else(|| r.get("rem_chassis_id").map(str::to_string))
        .unwrap_or_else(|| UNNAMED.into());
    // The chassis first — two `ap1.<site>` names share a first label
    // and are two devices — then the address, then the name.
    let id = format!(
        "p-{}",
        told.chassis
            .clone()
            .or_else(|| ip.map(str::to_string))
            .or_else(|| name.map(name_key).filter(|k| !k.is_empty()))
            .unwrap_or_else(|| label.clone())
    );
    if graph.nodes.iter().any(|n| n.id == id) {
        return id;
    }
    let described = r.get("rem_platform").map(model_and_version);
    let node = Node {
        id: id.clone(),
        name: label,
        kind: NodeKind::Neighbor,
        os: None,
        role: None,
        model: described.as_ref().map(|(model, _)| model.clone()),
        version: described.and_then(|(_, version)| version),
        serials: serial.into_iter().collect(),
        macs: told.chassis.iter().cloned().collect(),
        addresses: ip
            .map(|i| vec![(i.to_string(), None, None, true)])
            .unwrap_or_default(),
        mgmt_ip: ip.map(str::to_string),
        stack_kind: None,
        members: Vec::new(),
        pair: None,
        device_ids: Vec::new(),
        platform: r.get("rem_platform").map(str::to_string),
        capabilities: r.list("rem_caps"),
        routes: Vec::new(),
    };
    ids.index(&node);
    graph.nodes.push(node);
    id
}

/// A bundle's member ports, flags such as `(P)` stripped.
fn members_of(r: &Row) -> Vec<String> {
    let mut out: Vec<String> = r
        .list("members")
        .into_iter()
        .map(|m| m.split('(').next().unwrap_or(&m).trim().to_string())
        .filter(|m| !m.is_empty())
        .collect();
    if let Some(serde_json::Value::Array(a)) = r
        .extra
        .get("member_interface")
        .or_else(|| r.extra.get("members"))
    {
        out.extend(
            a.iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.split('(').next().unwrap_or(s).trim().to_string()),
        );
    }
    out.sort();
    out.dedup();
    out
}

pub fn collapse_bundles(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    // node → member port key → (bundle name, all member keys)
    let mut bundle_of: BTreeMap<String, BTreeMap<String, (String, Vec<String>)>> = BTreeMap::new();
    for d in devices {
        let Some(node) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        for r in d.rows("lag") {
            let Some(name) = r.get("name") else { continue };
            let members = members_of(r);
            let keys: Vec<String> = members.iter().map(|m| key(m)).collect();
            for k in &keys {
                bundle_of
                    .entry(node.clone())
                    .or_default()
                    .insert(k.clone(), (canonical(name), keys.clone()));
            }
        }
    }
    let lookup = |node: &str, port: &Option<String>| -> Option<(String, Vec<String>)> {
        port.as_deref()
            .and_then(|p| bundle_of.get(node).and_then(|m| m.get(&key(p)).cloned()))
    };
    // Group member links by (a node, a bundle, b node).
    let mut groups: BTreeMap<(String, String, String), Vec<usize>> = BTreeMap::new();
    for (i, l) in graph.links.iter().enumerate() {
        let (ba, bb) = (lookup(&l.a.node, &l.a.port), lookup(&l.b.node, &l.b.port));
        // Order-independent: when both ends list the bundle, the smaller
        // (node, bundle) is the near side whichever end first spoke.
        let (near, bundle, far) = match (&ba, &bb) {
            (Some(x), Some(y)) => {
                if (&l.a.node, &x.0) <= (&l.b.node, &y.0) {
                    (l.a.node.clone(), x.0.clone(), l.b.node.clone())
                } else {
                    (l.b.node.clone(), y.0.clone(), l.a.node.clone())
                }
            }
            (Some(b), None) => (l.a.node.clone(), b.0.clone(), l.b.node.clone()),
            (None, Some(b)) => (l.b.node.clone(), b.0.clone(), l.a.node.clone()),
            (None, None) => continue,
        };
        groups.entry((near, bundle, far)).or_default().push(i);
    }
    let mut remove: BTreeSet<usize> = BTreeSet::new();
    let mut add: Vec<Link> = Vec::new();
    let mut by_bundle: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for ((near, bundle, far), idx) in &groups {
        by_bundle
            .entry((near.clone(), bundle.clone()))
            .or_default()
            .insert(far.clone());
        let mut members = Vec::new();
        let mut evidence = Vec::new();
        let mut both = false;
        let mut conf: f32 = 0.0;
        let mut far_bundle: Option<String> = None;
        let mut kind = LinkKind::Lldp;
        for &i in idx {
            let l = &graph.links[i];
            let (np, fp) = if &l.a.node == near {
                (&l.a, &l.b)
            } else {
                (&l.b, &l.a)
            };
            members.push((
                np.port.clone().unwrap_or_default(),
                fp.port.clone().unwrap_or_default(),
            ));
            if far_bundle.is_none() {
                far_bundle = lookup(far, &fp.port).map(|b| b.0);
            }
            evidence.extend(l.evidence.iter().cloned());
            both |= l.both_directions;
            conf = conf.max(l.confidence);
            kind = l.kind;
            remove.insert(i);
        }
        members.sort();
        add.push(Link {
            a: End {
                node: near.clone(),
                port: Some(bundle.clone()),
            },
            b: End {
                node: far.clone(),
                port: far_bundle,
            },
            kind,
            confidence: conf,
            both_directions: both,
            bundle: Some(Bundle {
                a_name: Some(bundle.clone()),
                b_name: None,
                members,
            }),
            evidence,
        });
    }
    for l in add.iter_mut() {
        l.bundle.as_mut().unwrap().b_name = l.b.port.clone();
    }
    // Findings: a bundle whose cables reach two different boxes (unless the
    // two are a vPC/MLAG/VSX pair), and members with no cable seen.
    for ((node, bundle), fars) in &by_bundle {
        let fars: Vec<&String> = fars.iter().collect();
        if fars.len() > 1 {
            let paired = fars.len() == 2
                && graph
                    .node(fars[0])
                    .and_then(|n| n.pair.as_ref())
                    .map(|p| &p.1 == fars[1])
                    .unwrap_or(false);
            if !paired {
                graph.findings.push(Finding {
                    kind: "bundle_spans_devices".into(),
                    note: format!(
                        "{bundle} on {} has members cabled to {} different devices",
                        name_of(graph, node),
                        fars.len()
                    ),
                    nodes: std::iter::once(node.clone())
                        .chain(fars.iter().map(|s| (*s).clone()))
                        .collect(),
                });
            }
        }
        if let Some((_, all)) = bundle_of
            .get(node)
            .and_then(|m| m.values().find(|(n, _)| n == bundle))
        {
            let cabled: usize = add
                .iter()
                .filter(|l| &l.a.node == node && l.a.port.as_deref() == Some(bundle.as_str()))
                .map(|l| l.bundle.as_ref().map(|b| b.members.len()).unwrap_or(0))
                .sum();
            if cabled < all.len() {
                graph.findings.push(Finding {
                    kind: "bundle_member_unseen".into(),
                    note: format!(
                        "{bundle} on {} lists {} members; a neighbour was seen on {}",
                        name_of(graph, node),
                        all.len(),
                        cabled
                    ),
                    nodes: vec![node.clone()],
                });
            }
        }
    }
    let kept: Vec<Link> = graph
        .links
        .drain(..)
        .enumerate()
        .filter(|(i, _)| !remove.contains(i))
        .map(|(_, l)| l)
        .collect();
    graph.links = kept;
    graph.links.extend(add);
}

fn name_of(graph: &Graph, id: &str) -> String {
    graph
        .node(id)
        .map(|n| n.name.clone())
        .unwrap_or_else(|| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unifi_switch_s_port_is_its_lldp_description_not_its_id() {
        assert_eq!(
            far_port(None, Dialect::Other, "Port", Some("Port 2")).as_deref(),
            Some(canonical_in(Dialect::Other, "Port 2").as_str())
        );
        assert_eq!(
            far_port(None, Dialect::Other, "Gi0/9", Some("uplink to core")),
            Some(canonical_in(Dialect::Other, "Gi0/9"))
        );
    }
}
