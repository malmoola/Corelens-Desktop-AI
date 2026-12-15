//! A device's forwarding state, read from its rows: the addresses it owns,
//! its routing table merged per (VRF, prefix) with every next hop, ARP, the
//! MAC table, FHRP groups, STP-blocked ports, zones, policy routes, NAT rules,
//! firewall policies and tunnels. Nothing here is inferred beyond what a row
//! says; a table the collection did not fill is recorded as missing, so the
//! walk can say "not collected" rather than "no route".

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use corelens_topology::identity::name_key;
use corelens_topology::ifname::{key, mac};
use corelens_topology::{split_list, DeviceIn, Graph, LinkKind, NodeKind, Row};

/// A prefix, IPv4 or IPv6, its bits held in a `u128`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Prefix {
    pub v6: bool,
    pub addr: u128,
    pub len: u8,
}

fn bits(ip: IpAddr) -> (bool, u128) {
    match ip {
        IpAddr::V4(a) => (false, u128::from(u32::from(a))),
        IpAddr::V6(a) => (true, u128::from(a)),
    }
}

fn width(v6: bool) -> u8 {
    if v6 {
        128
    } else {
        32
    }
}

/// The mask of a prefix length in its family's width.
pub fn mask(len: u8, v6: bool) -> u128 {
    let w = width(v6);
    let len = len.min(w);
    let all = if v6 { u128::MAX } else { u128::from(u32::MAX) };
    if len == 0 {
        0
    } else {
        (all << (w - len)) & all
    }
}

impl Prefix {
    pub fn new(ip: IpAddr, len: u8) -> Prefix {
        let (v6, b) = bits(ip);
        let len = len.min(width(v6));
        Prefix {
            v6,
            addr: b & mask(len, v6),
            len,
        }
    }

    /// `192.0.2.0/24`, `192.0.2.0/255.255.255.0`, `192.0.2.0 255.255.255.0`,
    /// `2001:db8::/32`, or a bare address as a host prefix.
    pub fn parse(s: &str) -> Option<Prefix> {
        let s = s.trim();
        let (ip, len) = match s.split_once(['/', ' ']) {
            Some((a, l)) => (a.trim(), Some(l.trim())),
            None => (s, None),
        };
        let ip: IpAddr = ip.parse().ok()?;
        let w = width(ip.is_ipv6());
        let len = match len {
            None => w,
            Some(l) => l.parse::<u8>().ok().filter(|l| *l <= w).or_else(|| {
                if ip.is_ipv4() {
                    mask_len(l)
                } else {
                    None
                }
            })?,
        };
        Some(Prefix::new(ip, len))
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        let (v6, b) = bits(ip);
        v6 == self.v6 && b & mask(self.len, v6) == self.addr
    }

    pub fn is_default(&self) -> bool {
        self.len == 0
    }

    /// One address, not a subnet: a /32 or a /128.
    pub fn is_host(&self) -> bool {
        self.len == width(self.v6)
    }

    /// The prefix's first address.
    pub fn ip(&self) -> IpAddr {
        if self.v6 {
            IpAddr::V6(Ipv6Addr::from(self.addr))
        } else {
            IpAddr::V4(Ipv4Addr::from(self.addr as u32))
        }
    }
}

impl std::fmt::Display for Prefix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.ip(), self.len)
    }
}

/// An IPv6 link-local address (`fe80::/10`) — or an IPv4 one (`169.254/16`).
pub fn link_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V6(a) => (a.segments()[0] & 0xffc0) == 0xfe80,
        IpAddr::V4(a) => a.is_link_local(),
    }
}

/// A dotted IPv4 mask as a prefix length.
pub fn mask_len(m: &str) -> Option<u8> {
    let m: Ipv4Addr = m.trim().parse().ok()?;
    let bits = u32::from(m);
    (bits.leading_ones() + bits.trailing_zeros() == 32).then(|| bits.leading_ones() as u8)
}

/// Whether two addresses are of one family and `a <= x <= z`.
pub fn in_range(x: IpAddr, a: IpAddr, z: IpAddr) -> bool {
    let ((fx, bx), (fa, ba), (fz, bz)) = (bits(x), bits(a), bits(z));
    fx == fa && fa == fz && ba <= bx && bx <= bz
}

/// One VRF's name as the walk keys it: the global table under every
/// spelling vendors give it is `default`, and Junos's `.inet.0` is dropped.
pub fn vrf_name(v: Option<&str>) -> String {
    let v = v.map(str::trim).unwrap_or("");
    let v = v.strip_suffix(".inet.0").unwrap_or(v);
    match v.to_ascii_lowercase().as_str() {
        "" | "default" | "global" | "inet.0" | "master" | "main" | "-" | "n/a" => "default".into(),
        _ => v.to_string(),
    }
}

#[derive(Debug, Clone)]
pub struct Addr {
    pub ip: IpAddr,
    pub len: Option<u8>,
    pub iface: Option<String>,
    pub vrf: String,
}

impl Addr {
    pub fn subnet(&self) -> Option<Prefix> {
        let w = if self.ip.is_ipv6() { 128 } else { 32 };
        self.len.filter(|l| *l < w).map(|l| Prefix::new(self.ip, l))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NextHop {
    pub ip: Option<IpAddr>,
    pub iface: Option<String>,
    /// NX-OS's `203.0.113.4%default`: the next hop is resolved in that table.
    pub vrf: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RouteEntry {
    pub vrf: String,
    pub net: Prefix,
    /// The device's own word for it, as printed.
    pub proto: String,
    pub ad: Option<u32>,
    pub metric: Option<u32>,
    pub next_hops: Vec<NextHop>,
    /// The command whose rows it came from.
    pub command: String,
}

impl RouteEntry {
    /// Attached: the device's own subnet on an interface.
    pub fn is_connected(&self) -> bool {
        matches!(proto_word(&self.proto).as_str(), "connected" | "local")
    }
}

/// The routing protocol as one word, whatever the device printed.
pub fn proto_word(raw: &str) -> String {
    let t = raw.trim().trim_end_matches('*').trim();
    let first = t.split([' ', ',']).next().unwrap_or("");
    match first {
        "C" | "connected" | "Connected" | "direct" | "Direct" | "DIRECT" | "connect" => "connected",
        "L" | "local" | "Local" | "LOCAL" => "local",
        "S" | "static" | "Static" | "STATIC" | "S*" => "static",
        "O" | "IA" | "E1" | "E2" | "N1" | "N2" | "ospf" | "OSPF" | "o" | "O_INTRA" | "O_INTER"
        | "O_EXT_1" | "O_EXT_2" => "ospf",
        "B" | "bgp" | "BGP" | "b" | "iBGP" | "eBGP" | "ibgp" | "ebgp" => "bgp",
        "D" | "EX" | "eigrp" | "EIGRP" => "eigrp",
        "R" | "rip" | "RIP" => "rip",
        "i" | "L1" | "L2" | "isis" | "ISIS" | "IS-IS" | "ia" => "isis",
        other => return other.to_ascii_lowercase(),
    }
    .to_string()
}

#[derive(Debug, Clone)]
pub struct ArpEntry {
    pub ip: IpAddr,
    pub mac: String,
    pub iface: Option<String>,
    pub vrf: String,
}

#[derive(Debug, Clone)]
pub struct MacEntry {
    pub vlan: Option<String>,
    pub mac: String,
    pub iface: String,
    /// A MAC learned over VXLAN — the far VTEP's address, as NX-OS
    /// prints `nve1(192.0.2.12)` or Onyx's reader keeps `remote_ip`.
    pub vtep: Option<IpAddr>,
}

#[derive(Debug, Clone)]
pub struct Fhrp {
    pub proto: String,
    pub group: Option<String>,
    pub iface: Option<String>,
    pub vip: IpAddr,
    pub state: String,
    /// The member's priority in the group, when the row gave it.
    pub prio: Option<u32>,
    /// Whether the member is configured to preempt, when the row said.
    pub preempt: Option<bool>,
    /// GLBP: the group's forwarders as the reader lists them,
    /// `1 active 0007.b400.0a01 local, 2 listen 0007.b400.0a02 10.10.0.3`.
    pub forwarders: Option<String>,
    /// The step the row came from, and the command as sent when known.
    pub step: String,
    pub command: String,
    /// When the reply arrived, in ms since the epoch, where kept.
    pub at: Option<i64>,
}

impl Fhrp {
    /// Forwarding for the group: HSRP Active, VRRP Master.
    pub fn active(&self) -> bool {
        let s = self.state.to_ascii_lowercase();
        s.contains("active") || s.contains("master")
    }

    /// The run showed the member out of the group: Init (its interface
    /// down or the group not configured) or disabled.
    pub fn out_in_run(&self) -> bool {
        let s = self.state.trim().to_ascii_lowercase();
        s.starts_with("init") || s.starts_with("disabl") || s == "down"
    }
}

/// A policy route: matched on arrival, before the routing table.
#[derive(Debug, Clone, Default)]
pub struct PolicyRoute {
    pub seq: String,
    pub in_if: Option<String>,
    pub src: Option<String>,
    pub dst: Option<String>,
    pub proto: Option<String>,
    pub port: Option<String>,
    pub next_hop: Option<IpAddr>,
    pub out_if: Option<String>,
    pub vrf: Option<String>,
    /// The table the policy sends the packet to be looked up in
    /// (Junos `then routing-instance`, IOS `set vrf`).
    pub action_vrf: Option<String>,
    pub command: String,
}

#[derive(Debug, Clone, Default)]
pub struct NatRule {
    pub seq: String,
    pub kind: String,
    pub orig_src: Option<String>,
    pub orig_dst: Option<String>,
    pub trans_src: Option<String>,
    pub trans_dst: Option<String>,
    pub in_zone_if: Option<String>,
    pub out_zone_if: Option<String>,
    pub service: Option<String>,
    /// The section an ASA reads the rule in (1 manual, 2 object, 3 after
    /// the object rules); each numbers its rules from 1.
    pub section: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct FwPolicy {
    pub seq: String,
    pub name: Option<String>,
    pub src_zones: Vec<String>,
    pub dst_zones: Vec<String>,
    pub src_addr: Vec<String>,
    pub dst_addr: Vec<String>,
    pub services: Vec<String>,
    /// The rule's own source ports, apart from its services (an FMC
    /// rule's `sourcePorts`): empty is any.
    pub src_services: Vec<String>,
    pub action: String,
    pub enabled: bool,
    /// Read from an FMC rather than the device.
    pub from_fmc: bool,
    /// FortiOS `set nat enable` — the source leaves as the egress
    /// interface's address, or as `pool`'s when an IP pool is named.
    pub nat: bool,
    pub pool: Option<String>,
    /// The step whose reply the rule was read from.
    pub command: String,
    /// The steps whose replies defined the objects its lists named, each
    /// once, for the objects resolved.
    pub object_commands: Vec<String>,
}

impl FwPolicy {
    /// How the policy is named in a sentence: its name, else its number.
    pub fn label(&self) -> String {
        match (&self.name, self.seq.is_empty()) {
            (Some(n), true) => n.clone(),
            (Some(n), false) if n != &self.seq => format!("{n} ({})", self.seq),
            (Some(n), false) => n.clone(),
            (None, _) => format!("policy {}", self.seq),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Tunnel {
    pub name: String,
    pub kind: Option<String>,
    pub local_ip: Option<IpAddr>,
    pub remote_ip: Option<IpAddr>,
    /// The device says it is down.
    pub down: bool,
}

/// One collected box: every collection of it merged.
#[derive(Debug, Clone, Default)]
pub struct Box_ {
    pub node_id: String,
    pub name: String,
    pub os: Option<String>,
    pub role: Option<String>,
    pub host: String,
    pub addrs: Vec<Addr>,
    pub routes: Vec<RouteEntry>,
    /// The forwarding table, where one was collected — what the
    /// device actually forwards by. Walked in preference to `routes`.
    pub fib: Vec<RouteEntry>,
    pub arp: Vec<ArpEntry>,
    pub macs: Vec<MacEntry>,
    pub fhrp: Vec<Fhrp>,
    /// (STP instance or VLAN when the row said, port key) of blocked ports.
    pub stp_blocked: Vec<(Option<String>, String)>,
    /// zone name → port keys
    pub zones: BTreeMap<String, BTreeSet<String>>,
    pub pbr: Vec<PolicyRoute>,
    pub nat: Vec<NatRule>,
    pub fw: Vec<FwPolicy>,
    pub tunnels: Vec<Tunnel>,
    /// port key → interface MAC
    pub iface_mac: BTreeMap<String, String>,
    /// Every interface the box lists, by port key, address or not —
    /// a FortiOS policy names interfaces, and a VLAN interface carries none.
    pub ifaces: BTreeSet<String>,
    /// port key → the interface's name as the interface table first wrote
    /// it, for naming a port back to a person.
    pub iface_names: BTreeMap<String, String>,
    /// Interfaces the device reports down, by port key — a route
    /// out one carries nothing.
    pub down_ifaces: BTreeSet<String>,
    /// VLAN → the ports in it, from the `vlan` table and access
    /// ports' `interface.vlan`, so the VLAN a frame enters on a port is
    /// known where no SVI names it.
    pub vlan_ports: BTreeMap<String, BTreeSet<String>>,
    /// Trunk port key → the VLANs its configuration allows, as the
    /// device lists them (`10,20,30-32`), from the `trunk` table.
    pub trunk_vlans: BTreeMap<String, String>,
    /// Which discovery tables had rows for it.
    pub has: BTreeSet<String>,
    /// Where each policy applies (ASA `access-group`).
    pub bindings: Vec<Binding>,
    /// A zone's security level (ASA `nameif`), 0–100.
    pub security: BTreeMap<String, u8>,
    /// Each VRF's route-targets, (imported, exported).
    pub vrf_rts: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
    /// Where the firewall policy came from, when not the device's
    /// own CLI — `fmc` for an FTD whose rules its FMC gave.
    pub policy_from: Option<String>,
    /// Objects and groups, by what they stand for and name → what they
    /// stand for, each item a literal (`192.0.2.0/24`, `tcp/443`) or
    /// another object's name. An address and a service may share a name.
    pub objects: BTreeMap<(ObjectClass, String), Vec<String>>,
    /// Object → the step whose reply defined it.
    pub object_from: BTreeMap<(ObjectClass, String), String>,
}

/// What a firewall object stands for. Vendors keep addresses and
/// services in namespaces of their own, so one name may be both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectClass {
    Address,
    Service,
}

impl Box_ {
    /// What the object of this class and name stands for, if defined.
    pub fn object(&self, class: ObjectClass, name: &str) -> Option<&Vec<String>> {
        self.objects.get(&(class, name.to_string()))
    }
}

/// Whether an object row is an address or a service: by its `kind`
/// (`service` or `service-group`, against `address` or `address-group`)
/// where the reader gave one; else by the step that listed it (an ASA's
/// `object service`, a FortiOS `service custom`); else by its columns, a
/// row with a port or a protocol and no address being a service.
pub fn object_class(r: &Row) -> ObjectClass {
    if let Some(k) = opt(r, "kind") {
        return if k.to_ascii_lowercase().starts_with("service") {
            ObjectClass::Service
        } else {
            ObjectClass::Address
        };
    }
    if r.command.contains("service") {
        return ObjectClass::Service;
    }
    let address = ["host", "network", "range_start", "fqdn"]
        .iter()
        .any(|c| r.get(c).is_some());
    let service = ["port_op", "port_start", "protocol"]
        .iter()
        .any(|c| r.get(c).is_some());
    if service && !address {
        ObjectClass::Service
    } else {
        ObjectClass::Address
    }
}

/// Where a policy applies: inbound or outbound on an interface, or globally.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub policy: String,
    pub interface: Option<String>,
    /// `in`, `out` or `global`.
    pub direction: String,
}

impl Box_ {
    /// The other VRFs this one imports from, and the route-target
    /// that joins them — a VRF whose exports meet this one's imports.
    pub fn leaks_into(&self, vrf: &str) -> Vec<(String, String)> {
        let Some((imports, _)) = self.vrf_rts.get(vrf) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (other, (_, exports)) in &self.vrf_rts {
            if other == vrf {
                continue;
            }
            if let Some(rt) = exports.iter().find(|x| imports.contains(*x)) {
                out.push((other.clone(), rt.clone()));
            }
        }
        out
    }

    pub fn owns(&self, ip: IpAddr) -> bool {
        self.addrs.iter().any(|a| a.ip == ip)
    }

    pub fn addr_of(&self, ip: IpAddr) -> Option<&Addr> {
        self.addrs.iter().find(|a| a.ip == ip)
    }

    /// The interface address on the subnet holding `ip`.
    pub fn addr_on_subnet(&self, ip: IpAddr) -> Option<&Addr> {
        self.addrs
            .iter()
            .filter(|a| a.subnet().map(|n| n.contains(ip)).unwrap_or(false))
            .max_by_key(|a| a.len)
    }

    /// An address of this box on an interface, for a source address.
    pub fn address_on(&self, iface: &str) -> Option<IpAddr> {
        let k = key(iface);
        self.addrs
            .iter()
            .find(|a| a.iface.as_deref().map(key).as_deref() == Some(k.as_str()))
            .map(|a| a.ip)
    }

    pub fn arp_for(&self, ip: IpAddr) -> Option<&ArpEntry> {
        self.arp.iter().find(|a| a.ip == ip)
    }

    /// Where the MAC table learned a MAC, in the VLAN when one is known.
    pub fn port_for(&self, m: &str, vlan: Option<&str>) -> Option<&MacEntry> {
        let in_vlan = self.macs.iter().find(|e| {
            e.mac == m
                && vlan
                    .map(|v| e.vlan.as_deref().map(|x| x == v).unwrap_or(true))
                    .unwrap_or(true)
        });
        in_vlan.or_else(|| self.macs.iter().find(|e| e.mac == m))
    }

    /// The one VLAN a port is in — an access port; a trunk, in
    /// several, answers nothing.
    pub fn vlan_of_port(&self, port: &str) -> Option<String> {
        let k = key(port);
        let mut found = self
            .vlan_ports
            .iter()
            .filter(|(_, ports)| ports.contains(&k))
            .map(|(v, _)| v.clone());
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }

    /// Whether the VLAN table says a port is not in a VLAN it
    /// claims to be in (a known VLAN, a port outside it).
    pub fn port_outside_vlan(&self, port: &str, vlan: &str) -> bool {
        self.vlan_ports
            .get(vlan)
            .map(|ports| !ports.contains(&key(port)))
            .unwrap_or(false)
    }

    /// Whether a port carries a VLAN: a trunk by its allowed list, any port
    /// the VLAN table lists in the VLAN, an access port by its VLAN. `None`
    /// where no table says — a trunk on a platform with no trunk table, a
    /// routed port, or a device whose tables were not collected.
    pub fn carries(&self, port: &str, vlan: &str) -> Option<bool> {
        let k = key(port);
        if let Some(list) = self.trunk_vlans.get(&k) {
            return Some(vlan_listed(list, vlan));
        }
        if self
            .vlan_ports
            .get(vlan)
            .is_some_and(|ports| ports.contains(&k))
        {
            return Some(true);
        }
        self.vlan_of_port(port).map(|v| v == vlan)
    }

    pub fn blocked(&self, port: &str, vlan: Option<&str>) -> bool {
        let k = key(port);
        self.stp_blocked.iter().any(|(inst, p)| {
            p == &k && (inst.is_none() || vlan.is_none() || inst.as_deref() == vlan)
        })
    }

    /// Every key one port goes by on this box: its own, and on an ASA both
    /// the interface and its `nameif`, since the routes and ARP entries
    /// name the port by its `nameif` and the interface table by its name.
    pub fn port_keys(&self, port: &str) -> BTreeSet<String> {
        let k = key(port);
        let mut out = BTreeSet::from([k.clone()]);
        for (zone, ports) in self
            .zones
            .iter()
            .filter(|(z, _)| self.security.contains_key(*z))
        {
            if key(zone) == k || ports.contains(&k) {
                out.insert(key(zone));
                out.extend(ports.iter().cloned());
            }
        }
        out
    }

    /// The zones an interface is in, and the interface's own name — FortiOS
    /// writes interfaces where other vendors write zones.
    pub fn zones_of(&self, iface: Option<&str>) -> Vec<String> {
        let Some(iface) = iface else {
            return Vec::new();
        };
        let k = key(iface);
        let mut out: Vec<String> = self
            .zones
            .iter()
            .filter(|(_, ports)| ports.contains(&k))
            .map(|(z, _)| z.clone())
            .collect();
        out.push(iface.to_string());
        out
    }

    pub fn has_table(&self, t: &str) -> bool {
        self.has.contains(t)
    }

    /// The table the device forwards by — its forwarding table
    /// when one was collected, else its RIB.
    pub fn forwarding(&self) -> &Vec<RouteEntry> {
        if self.fib.is_empty() {
            &self.routes
        } else {
            &self.fib
        }
    }

    pub fn is_tunnel_iface(&self, iface: &str) -> Option<&Tunnel> {
        let k = key(iface);
        self.tunnels.iter().find(|t| key(&t.name) == k)
    }
}

/// A link end, as the walk follows cables.
#[derive(Debug, Clone)]
pub struct Cable {
    pub a: String,
    /// (key, the name as the device writes it) of each port at this end.
    pub a_ports: Vec<(String, String)>,
    pub b: String,
    pub b_ports: Vec<(String, String)>,
    pub inferred: bool,
}

/// Everything a trace reads.
#[derive(Debug, Clone, Default)]
pub struct Net {
    pub boxes: Vec<Box_>,
    pub cables: Vec<Cable>,
    pub by_ip: BTreeMap<IpAddr, usize>,
    /// The same, per VRF — two PEs carrying the same customer space
    /// are told apart by the table the next hop is looked up in.
    pub by_ip_vrf: BTreeMap<(String, IpAddr), usize>,
    pub by_mac: BTreeMap<String, usize>,
    pub by_node: BTreeMap<String, usize>,
    /// Names of neighbours nobody collected, by their advertised address.
    pub strangers: BTreeMap<IpAddr, String>,
    pub node_names: BTreeMap<String, String>,
}

fn ip(s: &str) -> Option<IpAddr> {
    s.trim().split(['/', '%']).next()?.trim().parse().ok()
}

fn opt(r: &Row, c: &str) -> Option<String> {
    r.get(c)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// A list column split on commas and semicolons (never on spaces: a mask
/// written `192.0.2.0 255.255.255.0` is one item).
pub fn items(r: &Row, c: &str) -> Vec<String> {
    let Some(v) = r.get(c) else { return Vec::new() };
    let v = v.trim().trim_matches(['[', ']']);
    v.split([',', ';', '\n'])
        .map(|s| s.trim().trim_matches(['"', '\'']).to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// A FortiOS rule on internet-service entries in place of addresses
/// (`internet-service-src enable` and its `…-name`, `…-group`, `…-custom`
/// lists) — each entry as `isdb:<name>`, which the firewall decides.
fn internet_service(r: &Row, field: &str) -> Option<Vec<String>> {
    let on = r
        .extra
        .get(field)
        .and_then(|v| v.as_str())
        .is_some_and(|v| v.eq_ignore_ascii_case("enable"));
    if !on {
        return None;
    }
    let mut out = Vec::new();
    for suffix in ["name", "group", "custom", "custom_group", "fortiguard"] {
        for v in r
            .extra
            .get(&format!("{field}_{suffix}"))
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            if let Some(n) = v
                .get("name")
                .and_then(|n| n.as_str())
                .or_else(|| v.as_str())
            {
                out.push(format!("isdb:{n}"));
            }
        }
    }
    Some(if out.is_empty() {
        vec!["isdb:(unnamed)".into()]
    } else {
        out
    })
}

/// An `enabled` column: absent means on.
fn enabled(v: Option<&str>) -> bool {
    let Some(v) = v else { return true };
    let v = v.trim().to_ascii_lowercase();
    !(v.starts_with("disabled")
        || matches!(
            v.as_str(),
            "no" | "false" | "disable" | "off" | "0" | "inactive"
        ))
}

/// A VLAN as its number: `VLAN0040`, `vlan 40` and `40` are all `40`.
fn vlan_word(v: &str) -> String {
    let digits = v.trim().trim_start_matches(|c: char| !c.is_ascii_digit());
    let n = digits.trim_start_matches('0');
    if n.is_empty() && !digits.is_empty() {
        "0".into()
    } else {
        n.to_string()
    }
}

/// Whether a trunk's VLAN list (`10,20,30-32`, `all`, `none`) holds a VLAN.
/// A list that cannot be read holds nothing.
fn vlan_listed(list: &str, vlan: &str) -> bool {
    let Ok(v) = vlan_word(vlan).parse::<u16>() else {
        return false;
    };
    let l = list.trim();
    if l.eq_ignore_ascii_case("all") {
        return true;
    }
    l.split(',').map(str::trim).any(|item| match item.split_once('-') {
        Some((a, z)) => matches!((a.trim().parse::<u16>(), z.trim().parse::<u16>()), (Ok(a), Ok(z)) if a <= v && v <= z),
        None => item.parse::<u16>() == Ok(v),
    })
}

/// Is a MAC-table port a real port (not the CPU, a router, a drop entry)?
/// An NVE / VXLAN interface, behind which a MAC is at another VTEP.
pub fn is_vtep_iface(p: &str) -> bool {
    let l = p.trim().to_ascii_lowercase();
    l.starts_with("nve") || l.starts_with("vxlan") || l.starts_with("vtep") || l.starts_with("vx")
}

fn real_port(p: &str) -> bool {
    let l = p.trim().to_ascii_lowercase();
    !(l.is_empty()
        || l == "cpu"
        || l.starts_with("router")
        || l.starts_with("sup-")
        || l == "drop"
        || l == "self"
        || l.starts_with("vlan"))
}

impl Net {
    /// Build from one run's devices and the graph P2 made of them.
    pub fn build(devices: &[DeviceIn], graph: &Graph) -> Net {
        let mut net = Net::default();
        for n in &graph.nodes {
            net.node_names.insert(n.id.clone(), n.name.clone());
            if n.kind == NodeKind::Neighbor {
                if let Some(a) = n.mgmt_ip.as_deref().and_then(ip) {
                    net.strangers.entry(a).or_insert_with(|| n.name.clone());
                }
                for (a, _, _, _) in &n.addresses {
                    if let Some(a) = ip(a) {
                        net.strangers.entry(a).or_insert_with(|| n.name.clone());
                    }
                }
            }
        }
        for node in graph.nodes.iter().filter(|n| n.kind == NodeKind::Collected) {
            let mine: Vec<&DeviceIn> = devices
                .iter()
                .filter(|d| node.device_ids.contains(&d.device_id))
                .collect();
            let mut b = Box_ {
                node_id: node.id.clone(),
                name: node.name.clone(),
                os: node.os.clone(),
                role: node.role.clone(),
                host: mine.first().map(|d| d.host.clone()).unwrap_or_default(),
                ..Default::default()
            };
            for d in &mine {
                read_device(d, &mut b);
            }
            let idx = net.boxes.len();
            // A link-local address is on every router's every link; it names
            // no device and is resolved on the link it is on.
            for a in b.addrs.iter().filter(|a| !link_local(a.ip)) {
                net.by_ip.entry(a.ip).or_insert(idx);
                net.by_ip_vrf.entry((a.vrf.clone(), a.ip)).or_insert(idx);
            }
            if let Some(h) = ip(&b.host) {
                net.by_ip.entry(h).or_insert(idx);
            }
            for m in node
                .macs
                .iter()
                .chain(node.members.iter().filter_map(|m| m.mac.as_ref()))
            {
                if let Some(m) = mac(m) {
                    net.by_mac.entry(m).or_insert(idx);
                }
            }
            for m in b.iface_mac.values() {
                net.by_mac.entry(m.clone()).or_insert(idx);
            }
            net.by_node.insert(node.id.clone(), idx);
            net.boxes.push(b);
        }
        for l in &graph.links {
            let (mut a_ports, mut b_ports) = (Vec::new(), Vec::new());
            let named = |p: &str| (key(p), p.to_string());
            if let Some(p) = &l.a.port {
                a_ports.push(named(p));
            }
            if let Some(p) = &l.b.port {
                b_ports.push(named(p));
            }
            if let Some(bundle) = &l.bundle {
                for (x, y) in &bundle.members {
                    a_ports.push(named(x));
                    b_ports.push(named(y));
                }
            }
            net.cables.push(Cable {
                a: l.a.node.clone(),
                a_ports,
                b: l.b.node.clone(),
                b_ports,
                inferred: matches!(l.kind, LinkKind::InferredMac | LinkKind::Description),
            });
        }
        net
    }

    /// The box holding `ip` in `vrf` — in that table first, then the
    /// global one (a next hop may leave the VRF), then anywhere.
    pub fn box_at(&self, vrf: &str, ip: IpAddr) -> Option<usize> {
        self.by_ip_vrf
            .get(&(vrf.to_string(), ip))
            .or_else(|| self.by_ip_vrf.get(&("default".to_string(), ip)))
            .or_else(|| self.by_ip.get(&ip))
            .copied()
    }

    pub fn find_box(&self, name_or_ip: &str) -> Option<usize> {
        let t = name_or_ip.trim();
        if let Some(a) = ip(t).filter(|_| t.parse::<IpAddr>().is_ok()) {
            return self.by_ip.get(&a).copied();
        }
        let k = name_key(t);
        self.boxes.iter().position(|b| name_key(&b.name) == k)
    }

    /// What is on the far side of a box's port: (node id, its port key).
    pub fn across(&self, b: usize, port: &str) -> Option<(String, Option<String>)> {
        let me = &self.boxes[b].node_id;
        let k = key(port);
        for c in &self.cables {
            if &c.a == me {
                if let Some(i) = c.a_ports.iter().position(|(p, _)| p == &k) {
                    return Some((
                        c.b.clone(),
                        c.b_ports
                            .get(i)
                            .or_else(|| c.b_ports.first())
                            .map(|(_, n)| n.clone()),
                    ));
                }
            }
            if &c.b == me {
                if let Some(i) = c.b_ports.iter().position(|(p, _)| p == &k) {
                    return Some((
                        c.a.clone(),
                        c.a_ports
                            .get(i)
                            .or_else(|| c.a_ports.first())
                            .map(|(_, n)| n.clone()),
                    ));
                }
            }
        }
        None
    }
}

impl Box_ {
    /// One device's box on its own, read from its rows as [`Net::build`]
    /// reads each collection of it, for a reader that wants one device's
    /// policy and objects without the run's graph.
    pub fn of_device(d: &DeviceIn) -> Box_ {
        let mut b = Box_ {
            node_id: d.device_id.clone(),
            name: d.device_id.clone(),
            os: d.os.clone(),
            role: d.role.clone(),
            host: d.host.clone(),
            ..Default::default()
        };
        read_device(d, &mut b);
        b
    }
}

fn read_device(d: &DeviceIn, b: &mut Box_) {
    for (t, rows) in &d.tables {
        if !rows.is_empty() {
            b.has.insert(t.clone());
        }
    }
    // Interface → VRF, from the vrf table's interface lists.
    let mut iface_vrf: BTreeMap<String, String> = BTreeMap::new();
    for r in d.rows("vrf") {
        let Some(name) = opt(r, "name") else { continue };
        for i in r.list("interfaces") {
            iface_vrf.insert(key(&i), vrf_name(Some(&name)));
        }
        let rts = b.vrf_rts.entry(vrf_name(Some(&name))).or_default();
        rts.0.extend(r.list("rt_import"));
        rts.1.extend(r.list("rt_export"));
    }
    for r in d.rows("vlan") {
        if let (Some(v), ports) = (r.get("vlan_id"), r.list("ports")) {
            let set = b.vlan_ports.entry(v.trim().to_string()).or_default();
            set.extend(ports.iter().map(|p| key(p)));
        }
    }
    for r in d.rows("trunk") {
        if let (Some(n), Some(list)) = (r.get("interface"), r.get("allowed_vlans")) {
            b.trunk_vlans.insert(key(n), list.trim().to_string());
        }
    }
    for r in d.rows("interface") {
        if let (Some(n), Some(v)) = (r.get("name"), r.get("vlan")) {
            if r.get("mode")
                .map(|m| m.to_ascii_lowercase().contains("access"))
                .unwrap_or(false)
                && v.trim().chars().all(|c| c.is_ascii_digit())
                && !v.trim().is_empty()
            {
                b.vlan_ports
                    .entry(v.trim().to_string())
                    .or_default()
                    .insert(key(n));
            }
        }
        if let Some(n) = r.get("name") {
            b.ifaces.insert(key(n));
            if !n.trim().is_empty() {
                b.iface_names
                    .entry(key(n))
                    .or_insert_with(|| n.trim().to_string());
            }
            if r.get("oper").map(is_down).unwrap_or(false)
                || r.get("admin").map(is_down).unwrap_or(false)
            {
                b.down_ifaces.insert(key(n));
            }
        }
        if let (Some(n), Some(m)) = (r.get("name"), r.get("mac").and_then(mac)) {
            b.iface_mac.entry(key(n)).or_insert(m);
        }
    }
    for r in d.rows("ip_address") {
        let Some(raw) = r.get("ip") else { continue };
        let (addr, len) = corelens_topology::identity::split_prefix(raw, r.get("prefixlen"));
        let Some(a) = ip(&addr) else { continue };
        let iface = opt(r, "interface");
        let vrf = match r.get("vrf") {
            Some(v) => vrf_name(Some(v)),
            None => iface
                .as_deref()
                .and_then(|i| iface_vrf.get(&key(i)).cloned())
                .unwrap_or_else(|| "default".into()),
        };
        if !b.addrs.iter().any(|x| x.ip == a && x.vrf == vrf) {
            b.addrs.push(Addr {
                ip: a,
                len,
                iface,
                vrf,
            });
        }
    }
    read_routes(d, b);
    // A local /32 is the device saying the address is its own (IOS `L`,
    // NX-OS `local`), which is enough when the address table was not read.
    let owned: Vec<Addr> = b
        .forwarding()
        .iter()
        .filter(|r| r.net.is_host() && proto_word(&r.proto) == "local")
        .filter_map(|r| {
            let ip = r.net.ip();
            let iface = r.next_hops.iter().find_map(|h| h.iface.clone());
            let len = b
                .forwarding()
                .iter()
                .filter(|c| {
                    c.vrf == r.vrf
                        && proto_word(&c.proto) == "connected"
                        && !c.net.is_host()
                        && c.net.contains(ip)
                })
                .map(|c| c.net.len)
                .max();
            (!b.addrs.iter().any(|a| a.ip == ip && a.vrf == r.vrf)).then(|| Addr {
                ip,
                len,
                iface,
                vrf: r.vrf.clone(),
            })
        })
        .collect();
    b.addrs.extend(owned);
    for r in d.rows("arp") {
        let (Some(a), Some(m)) = (r.get("ip").and_then(ip), r.get("mac").and_then(mac)) else {
            continue;
        };
        b.arp.push(ArpEntry {
            ip: a,
            mac: m,
            iface: opt(r, "interface"),
            vrf: vrf_name(r.get("vrf")),
        });
    }
    for r in d.rows("mac_table") {
        let (Some(m), Some(p)) = (r.get("mac").and_then(mac), r.get("interface")) else {
            continue;
        };
        let remote = r
            .extra
            .get("remote_ip")
            .and_then(serde_json::Value::as_str)
            .and_then(ip);
        // Several ports in one row are several entries; a port whose name
        // has a space in it (`Port 3`) is one.
        for p in split_list(p)
            .iter()
            .map(String::as_str)
            .filter(|p| real_port(p))
        {
            // `nve1(192.0.2.12)`: the VTEP in the port's parentheses.
            let (iface, vtep) = match p.split_once('(') {
                Some((i, rest)) if is_vtep_iface(i) => {
                    (i.to_string(), rest.trim_end_matches(')').parse().ok())
                }
                _ => (p.to_string(), if is_vtep_iface(p) { remote } else { None }),
            };
            b.macs.push(MacEntry {
                vlan: r.get("vlan").map(vlan_word).filter(|v| !v.is_empty()),
                mac: m.clone(),
                iface,
                vtep,
            });
        }
    }
    for r in d.rows("fhrp") {
        let Some(vip) = r.get("vip").and_then(ip) else {
            continue;
        };
        let extra = |k: &str| {
            r.extra
                .get(k)
                .and_then(serde_json::Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        // HSRP prints `P`, VRRP `Y` or `N`; a blank column is no preempt.
        let preempt = extra("preempt").map(|p| {
            matches!(
                p.to_ascii_lowercase().as_str(),
                "p" | "y" | "yes" | "true" | "enabled"
            )
        });
        b.fhrp.push(Fhrp {
            proto: opt(r, "proto").unwrap_or_else(|| "fhrp".into()),
            group: opt(r, "group"),
            iface: opt(r, "interface"),
            vip,
            state: opt(r, "state").unwrap_or_default(),
            prio: opt(r, "prio").and_then(|p| p.parse().ok()),
            preempt,
            forwarders: extra("forwarders"),
            step: r.command.clone(),
            command: opt(r, "_cmd").unwrap_or_else(|| r.command.clone()),
            at: r.at,
        });
    }
    for r in d.rows("stp") {
        let (Some(port), Some(state)) = (r.get("interface"), r.get("state")) else {
            continue;
        };
        let s = state.to_ascii_lowercase();
        if s.starts_with("blk")
            || s.contains("block")
            || s.contains("discard")
            || s.starts_with("bkn")
            || s == "dis"
        {
            b.stp_blocked.push((
                r.get("instance").map(vlan_word).filter(|v| !v.is_empty()),
                key(port),
            ));
        }
    }
    for r in d.rows("fw_zone") {
        let Some(z) = opt(r, "name") else { continue };
        if let Some(level) = r
            .extra
            .get("security")
            .and_then(|v| v.as_str())
            .and_then(|v| v.trim().parse::<u8>().ok())
        {
            b.security.insert(z.clone(), level);
        }
        let ports = b.zones.entry(z).or_default();
        for i in r.list("interfaces") {
            ports.insert(key(&i));
        }
    }
    for r in d.rows("fw_binding") {
        let (Some(policy), Some(direction)) = (opt(r, "policy"), opt(r, "direction")) else {
            continue;
        };
        b.bindings.push(Binding {
            policy,
            interface: opt(r, "interface"),
            direction: direction.to_ascii_lowercase(),
        });
    }
    read_objects(d, b);
    for r in d.rows("policy_route") {
        b.pbr.push(PolicyRoute {
            seq: opt(r, "seq").unwrap_or_default(),
            in_if: opt(r, "in_if"),
            src: opt(r, "src"),
            dst: opt(r, "dst"),
            proto: opt(r, "proto"),
            port: opt(r, "port"),
            next_hop: r.get("action_nh").and_then(ip),
            out_if: opt(r, "action_if"),
            vrf: opt(r, "vrf"),
            action_vrf: opt(r, "action_vrf"),
            command: r.command.clone(),
        });
    }
    for r in d.rows("nat_rule") {
        // An ASA rule marked `inactive` translates nothing.
        if r.extra
            .get("inactive")
            .and_then(|v| v.as_str())
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false)
        {
            continue;
        }
        b.nat.push(NatRule {
            seq: opt(r, "seq").unwrap_or_default(),
            kind: opt(r, "type").unwrap_or_default().to_ascii_lowercase(),
            orig_src: opt(r, "orig_src"),
            orig_dst: opt(r, "orig_dst"),
            trans_src: opt(r, "trans_src"),
            trans_dst: opt(r, "trans_dst"),
            in_zone_if: opt(r, "in_zone_if"),
            out_zone_if: opt(r, "out_zone_if"),
            service: opt(r, "service"),
            section: r
                .extra
                .get("nat_section_number")
                .and_then(|v| v.as_str())
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
        });
    }
    for r in d.rows("fw_policy") {
        b.fw.push(FwPolicy {
            seq: opt(r, "seq").unwrap_or_default(),
            name: opt(r, "name"),
            src_zones: items(r, "src_zones"),
            dst_zones: items(r, "dst_zones"),
            src_addr: internet_service(r, "internet_service_src")
                .unwrap_or_else(|| items(r, "src_addr")),
            dst_addr: internet_service(r, "internet_service")
                .unwrap_or_else(|| items(r, "dst_addr")),
            services: items(r, "services"),
            src_services: r
                .extra
                .get("source_ports")
                .and_then(|v| v.as_str())
                .map(|v| {
                    v.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default(),
            action: opt(r, "action").unwrap_or_default(),
            enabled: enabled(r.get("enabled")),
            from_fmc: r.command.starts_with("fmc_"),
            // Absent means no NAT: `enabled` reads absent as on, which is right for a policy and wrong here.
            nat: opt(r, "nat").map(|v| enabled(Some(&v))).unwrap_or(false),
            pool: opt(r, "pool").filter(|p| !p.trim().is_empty() && p.trim() != "-"),
            command: r.command.clone(),
            object_commands: Vec::new(),
        });
    }
    // An FTD's rules from its FMC are the policy; the access list
    // its CLI shows (`CSM_FW_ACL_`) is the same policy compiled, and its
    // `access-group` binding says nothing the zones do not.
    if d.rows("fw_policy")
        .iter()
        .any(|r| r.command.starts_with("fmc_"))
    {
        b.policy_from = Some("fmc".into());
    }
    if b.policy_from.as_deref() == Some("fmc") {
        let fmc_rows: Vec<&Row> = d
            .rows("fw_policy")
            .iter()
            .filter(|r| r.command.starts_with("fmc_"))
            .collect();
        if !fmc_rows.is_empty() {
            b.fw.retain(|p| p.from_fmc);
        }
        b.bindings.clear();
    }
    expand_policies(b);
    for r in d.rows("tunnel") {
        let Some(name) = opt(r, "name") else { continue };
        let down = r.get("state").map(is_down).unwrap_or(false);
        b.tunnels.push(Tunnel {
            name,
            kind: opt(r, "kind"),
            local_ip: r.get("local_ip").and_then(ip),
            remote_ip: r.get("remote_ip").and_then(ip),
            down,
        });
    }
}

/// An interface or tunnel state word that means it carries nothing:
/// IOS `down` / `administratively down` / `notconnect`,
/// Junos `down`, NX-OS `err-disabled`, FortiOS `down`, PAN-OS `down`.
pub fn is_down(state: &str) -> bool {
    let s = state.trim().to_ascii_lowercase();
    let s = s.replace(['-', '_'], " ");
    matches!(
        s.as_str(),
        "down"
            | "dn"
            | "administratively down"
            | "admin down"
            | "adm down"
            | "notconnect"
            | "not connect"
            | "notconnected"
            | "not connected"
            | "disabled"
            | "err disabled"
            | "errdisabled"
            | "lower layer down"
            | "inactive"
            | "shutdown"
            | "sfp not inserted"
            | "xcvr absent"
            | "notpresent"
            | "not present"
            | "link down"
            | "nolink"
    ) || s.starts_with("admin")
        || s.starts_with("err disabled")
}

/// Route rows merged per (VRF, prefix, protocol): a template writes one row
/// per next hop, and equal-cost next hops are one route with several.
fn read_routes(d: &DeviceIn, b: &mut Box_) {
    let mut routes = std::mem::take(&mut b.routes);
    read_route_table(d, "route", &mut routes);
    let mut fib = std::mem::take(&mut b.fib);
    read_route_table(d, "fib", &mut fib);
    // Comware and NX-OS write an attached subnet with the device's own
    // address as its next hop. That is no next hop: followed, it was found
    // to be no other device, and the trace ended at the device's own port
    // with the host one step on. The route leaves by the interface.
    for route in routes.iter_mut().chain(fib.iter_mut()) {
        for hop in &mut route.next_hops {
            let own = hop.ip.and_then(|ip| b.addrs.iter().find(|a| a.ip == ip));
            if let Some(own) = own {
                hop.iface = hop.iface.take().or_else(|| own.iface.clone());
                hop.ip = None;
            }
        }
    }
    b.routes = routes;
    b.fib = fib;
}

fn read_route_table(d: &DeviceIn, table: &str, into: &mut Vec<RouteEntry>) {
    for r in d.rows(table) {
        let Some(p) = r.get("prefix") else { continue };
        // Iproute2 and esxcli write the default route as `default`.
        let v6 = r.get("next_hop").map(|h| h.contains(':')).unwrap_or(false);
        let p = if p.eq_ignore_ascii_case("default") {
            if v6 {
                "::/0"
            } else {
                "0.0.0.0/0"
            }
        } else {
            p
        };
        let (net, len) = corelens_topology::identity::split_prefix(p, r.get("mask"));
        let Some(net_ip) = ip(&net) else { continue };
        // The kernel prints a route to one host without its length
        // (`10.0.0.12`). Only in the kernel's own table: an address with no
        // mask from another reader may be a classful network, and is left
        // out as it always was.
        let one_host = || {
            r.command
                .starts_with("ip_j_route")
                .then_some(if net_ip.is_ipv4() { 32 } else { 128 })
        };
        let Some(len) = len
            .or_else(|| net_ip.is_unspecified().then_some(0))
            .or_else(one_host)
        else {
            continue;
        };
        let vrf = vrf_name(r.get("vrf"));
        let net = Prefix::new(net_ip, len);
        let proto = r.get("proto").unwrap_or("").to_string();
        let hops_raw = r.list("next_hop");
        // IOS's template keeps a next hop's own table apart: `NEXTHOP_VRF`.
        let row_nh_vrf = r
            .extra
            .get("nexthop_vrf")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|v| vrf_name(Some(v)));
        let ifaces = r.list("interface");
        let mut next_hops = Vec::new();
        for (i, h) in hops_raw.iter().enumerate() {
            // An unspecified next hop (`0.0.0.0`, `::` — Windows' on-link) is no next hop.
            let Some(a) = ip(h).filter(|a| !a.is_unspecified()) else {
                continue;
            };
            let nh_vrf = h
                .split_once('%')
                .map(|(_, v)| vrf_name(Some(v)))
                .or_else(|| row_nh_vrf.clone());
            let iface = ifaces
                .get(i)
                .cloned()
                .or_else(|| (ifaces.len() == 1).then(|| ifaces[0].clone()));
            next_hops.push(NextHop {
                ip: Some(a),
                iface,
                vrf: nh_vrf,
            });
        }
        if next_hops.is_empty() {
            for i in &ifaces {
                next_hops.push(NextHop {
                    ip: None,
                    iface: Some(i.clone()),
                    vrf: None,
                });
            }
        }
        let num = |c: &str| r.get(c).and_then(|v| v.trim().parse::<u32>().ok());
        match into
            .iter_mut()
            .find(|x| x.vrf == vrf && x.net == net && x.proto == proto)
        {
            Some(existing) => {
                for h in next_hops {
                    if !existing.next_hops.contains(&h) {
                        existing.next_hops.push(h);
                    }
                }
            }
            None => into.push(RouteEntry {
                vrf,
                net,
                proto,
                ad: num("ad"),
                metric: num("metric"),
                next_hops,
                command: if table == "fib" {
                    format!("fib:{}", r.command)
                } else {
                    r.command.clone()
                },
            }),
        }
    }
}

/// A service row's protocol and destination port in the `proto/port` form.
fn object_service(r: &Row) -> String {
    let proto = opt(r, "protocol")
        .unwrap_or_else(|| "ip".into())
        .to_ascii_lowercase();
    let (op, a, z) = (opt(r, "port_op"), opt(r, "port_start"), opt(r, "port_end"));
    match (op.as_deref(), a, z) {
        (Some("eq"), Some(a), _) | (None, Some(a), None) => format!("{proto}/{a}"),
        (Some("range"), Some(a), Some(z)) => format!("{proto}/{a}-{z}"),
        (Some("lt"), Some(a), _) => format!("{proto}/lt {a}"),
        (Some("gt"), Some(a), _) => format!("{proto}/gt {a}"),
        (None, None, None) => proto,
        (op, a, _) => format!("{proto} {} {}", op.unwrap_or(""), a.unwrap_or_default()),
    }
}

/// A service row's source-port condition, as the firewall matcher reads
/// it after ` source `: an ASA template's operator and ports (`eq 514`,
/// `range 1024 65535`), or PAN-OS's ports as written (`514`, `80,443`).
fn object_source(r: &Row) -> Option<String> {
    let extra = |k: &str| {
        r.extra
            .get(k)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    if let (Some(op), Some(a)) = (extra("src_operator"), extra("src_port_start")) {
        return Some(match extra("src_port_end") {
            Some(z) => format!("{op} {a} {z}"),
            None => format!("{op} {a}"),
        });
    }
    extra("source_port").filter(|p| !p.eq_ignore_ascii_case("any"))
}

/// One object row as the literal it stands for: a host, a prefix, a range,
/// a service in the `proto/port` form (with ` source <ports>` after it
/// where it names a source port), or a member object's name.
fn object_item(r: &Row, service: bool) -> Option<String> {
    if let Some(m) = opt(r, "member") {
        return Some(m);
    }
    if service {
        // A service row that names neither a protocol nor a port says
        // nothing it matches: never read as every service, whatever
        // source port it names.
        if opt(r, "protocol").is_none()
            && opt(r, "port_op").is_none()
            && opt(r, "port_start").is_none()
        {
            return None;
        }
        let item = object_service(r);
        return Some(match object_source(r) {
            Some(src) => format!("{item} source {src}"),
            None => item,
        });
    }
    if let Some(h) = opt(r, "host") {
        return Some(h);
    }
    if let Some(n) = opt(r, "network") {
        return Some(match opt(r, "mask") {
            Some(m) if m.contains('.') => format!("{n} {m}"),
            Some(m) => format!("{n}/{m}"),
            None => n,
        });
    }
    if let (Some(a), Some(z)) = (opt(r, "range_start"), opt(r, "range_end")) {
        return Some(format!("{a}-{z}"));
    }
    None
}

/// Object and group definitions, by class (`object_class`) and name.
///
/// PAN-OS defines objects in `shared` and in each virtual system, and a
/// virtual system's object of a name overrides the shared one for that
/// system's rules alone. The rows say where each object was defined
/// (`scope`) but not which virtual system a rule is in, so a name defined
/// differently in two scopes is held with no definition: it stays as
/// written and decides nothing, never the union of both.
fn read_objects(d: &DeviceIn, b: &mut Box_) {
    let mut scoped: BTreeMap<(ObjectClass, String), BTreeMap<String, Vec<String>>> =
        BTreeMap::new();
    for r in d.rows("fw_object") {
        let Some(name) = opt(r, "name") else { continue };
        let class = object_class(r);
        let key = (class, name);
        let scope = opt(r, "scope")
            .or_else(|| {
                r.extra
                    .get("scope")
                    .and_then(|v| v.as_str())
                    .map(|v| v.trim().to_string())
            })
            .unwrap_or_default();
        b.object_from
            .entry(key.clone())
            .or_insert_with(|| r.command.clone());
        let items = scoped.entry(key).or_default().entry(scope).or_default();
        // A FortiOS or PAN-OS group lists its members in one row.
        if let Some(m) = items_of_row(r) {
            items.extend(m);
        }
    }
    let set = |v: &Vec<String>| v.iter().cloned().collect::<BTreeSet<String>>();
    for (key, scopes) in scoped {
        let mut defs = scopes.into_values();
        let first = defs.next().unwrap_or_default();
        let one = defs.all(|d| set(&d) == set(&first));
        let items = b.objects.entry(key).or_default();
        if one {
            items.extend(first);
        }
    }
}

/// What one object row holds: a group's members, or the one address or
/// service it is; `None` where it holds neither.
fn items_of_row(r: &Row) -> Option<Vec<String>> {
    let members = items(r, "member");
    if members.len() > 1 {
        return Some(members);
    }
    object_item(r, object_class(r) == ObjectClass::Service).map(|i| vec![i])
}

type Objects = BTreeMap<(ObjectClass, String), Vec<String>>;

/// A list with every object name of `class` it can resolve replaced by
/// what it stands for (a group's members are of its class); a name it
/// cannot resolve is left as written, and decided downstream as unknown.
fn expand(items: &[String], class: ObjectClass, objects: &Objects) -> Vec<String> {
    expand_noting(items, class, objects, &mut BTreeSet::new())
}

/// `expand`, noting in `used` each object it resolved.
fn expand_noting(
    items: &[String],
    class: ObjectClass,
    objects: &Objects,
    used: &mut BTreeSet<(ObjectClass, String)>,
) -> Vec<String> {
    fn go(
        item: &str,
        class: ObjectClass,
        objects: &Objects,
        depth: usize,
        out: &mut Vec<String>,
        used: &mut BTreeSet<(ObjectClass, String)>,
    ) {
        let key = (class, item.to_string());
        match objects.get(&key) {
            Some(members) if depth < 8 && !members.is_empty() => {
                used.insert(key);
                for m in members {
                    go(m, class, objects, depth + 1, out, used);
                }
            }
            _ => {
                if !out.iter().any(|x| x == item) {
                    out.push(item.to_string());
                }
            }
        }
    }
    let mut out = Vec::new();
    for i in items {
        // An ASA line's own source port (`WEB-PORTS source eq 5000`) is
        // kept apart from the name, and goes with each item it stands for.
        let (name, source) = match class {
            ObjectClass::Service => crate::firewall::split_source(i),
            _ => (i.as_str(), None),
        };
        match source {
            Some(src) => {
                let mut each = Vec::new();
                go(name, class, objects, 0, &mut each, used);
                for e in each {
                    let item = format!("{e} source {src}");
                    if !out.contains(&item) {
                        out.push(item);
                    }
                }
            }
            None => go(i, class, objects, 0, &mut out, used),
        }
    }
    out
}

fn expand_policies(b: &mut Box_) {
    if b.objects.is_empty() {
        return;
    }
    let objects = b.objects.clone();
    for p in &mut b.fw {
        let mut used = BTreeSet::new();
        p.src_addr = expand_noting(&p.src_addr, ObjectClass::Address, &objects, &mut used);
        p.dst_addr = expand_noting(&p.dst_addr, ObjectClass::Address, &objects, &mut used);
        p.services = expand_noting(&p.services, ObjectClass::Service, &objects, &mut used);
        p.src_services = expand_noting(&p.src_services, ObjectClass::Service, &objects, &mut used);
        for key in &used {
            if let Some(c) = b
                .object_from
                .get(key)
                .filter(|c| *c != &p.command && !p.object_commands.contains(c))
            {
                p.object_commands.push(c.clone());
            }
        }
    }
    for n in &mut b.nat {
        for f in [
            &mut n.orig_src,
            &mut n.orig_dst,
            &mut n.trans_src,
            &mut n.trans_dst,
        ] {
            if let Some(v) = f.clone() {
                let e = expand(std::slice::from_ref(&v), ObjectClass::Address, &objects);
                if e.len() == 1 {
                    *f = Some(e[0].clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A switch that names its ports `Port N` learns a MAC on one port,
    /// not on a port called `Port` and another called `3`; several ports in
    /// one row are still several.
    #[test]
    fn a_mac_learned_on_a_port_named_with_a_space_is_on_that_port() {
        let learned = |iface: &str, m: &str| Row {
            command: "swctrl_mac_show".into(),
            columns: [("interface", iface), ("mac", m), ("vlan", "1")]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            ..Row::default()
        };
        let d = DeviceIn {
            device_id: "sw".into(),
            host: "192.0.2.112".into(),
            tables: [(
                "mac_table".to_string(),
                vec![
                    learned("Port 3", "02:00:00:00:e0:03"),
                    learned("Gi1/0/1 Gi1/0/2", "02:00:00:00:e0:04"),
                    learned("nve1(192.0.2.12)", "02:00:00:00:e0:05"),
                ],
            )]
            .into(),
            ..DeviceIn::default()
        };
        let mut b = Box_::default();
        read_device(&d, &mut b);
        let on: Vec<(&str, &str)> = b
            .macs
            .iter()
            .map(|m| (m.mac.as_str(), m.iface.as_str()))
            .collect();
        assert_eq!(
            on,
            vec![
                ("02000000e003", "Port 3"),
                ("02000000e004", "Gi1/0/1"),
                ("02000000e004", "Gi1/0/2"),
                ("02000000e005", "nve1"),
            ]
        );
        assert_eq!(b.macs[3].vtep, "192.0.2.12".parse().ok());
    }

    #[test]
    fn an_asa_port_goes_by_its_interface_and_its_nameif() {
        let mut b = Box_::default();
        b.zones
            .insert("dmz".into(), [key("GigabitEthernet1/3"), key("dmz")].into());
        b.security.insert("dmz".into(), 50);
        // A FortiOS zone of two ports is no other name of either.
        b.zones
            .insert("lan".into(), [key("port2"), key("port3")].into());
        let dmz: BTreeSet<String> = [key("GigabitEthernet1/3"), key("dmz")].into();
        assert_eq!(b.port_keys("Gi1/3"), dmz);
        assert_eq!(b.port_keys("dmz"), dmz);
        assert_eq!(b.port_keys("port2"), [key("port2")].into());
        assert_eq!(b.port_keys("lan"), [key("lan")].into());
    }

    #[test]
    fn prefixes_in_every_spelling() {
        assert_eq!(
            Prefix::parse("192.0.2.0/24").unwrap().to_string(),
            "192.0.2.0/24"
        );
        assert_eq!(
            Prefix::parse("192.0.2.9/255.255.255.0")
                .unwrap()
                .to_string(),
            "192.0.2.0/24"
        );
        assert_eq!(
            Prefix::parse("192.0.2.9 255.255.255.0")
                .unwrap()
                .to_string(),
            "192.0.2.0/24"
        );
        assert_eq!(
            Prefix::parse("192.0.2.9").unwrap().to_string(),
            "192.0.2.9/32"
        );
        // IPv6, and never across families.
        let v6 = Prefix::parse("2001:db8:1::/48").unwrap();
        assert_eq!(v6.to_string(), "2001:db8:1::/48");
        assert!(v6.contains("2001:db8:1:2::10".parse().unwrap()));
        assert!(!v6.contains("2001:db8:2::10".parse().unwrap()));
        assert!(Prefix::parse("::/0")
            .unwrap()
            .contains("2001:db8::1".parse().unwrap()));
        assert!(!Prefix::parse("0.0.0.0/0")
            .unwrap()
            .contains("2001:db8::1".parse().unwrap()));
        assert!(!Prefix::parse("::/0")
            .unwrap()
            .contains("192.0.2.1".parse().unwrap()));
        assert!(Prefix::parse("2001:db8::1").unwrap().is_host());
        assert!(Prefix::parse("0.0.0.0/0")
            .unwrap()
            .contains("203.0.113.1".parse().unwrap()));
        assert!(!Prefix::parse("192.0.2.0/25")
            .unwrap()
            .contains("192.0.2.200".parse().unwrap()));
        assert_eq!(Prefix::parse("not an address"), None);
    }

    #[test]
    fn the_global_table_under_its_names() {
        for v in [
            None,
            Some(""),
            Some("default"),
            Some("global"),
            Some("inet.0"),
            Some("master"),
        ] {
            assert_eq!(vrf_name(v), "default");
        }
        assert_eq!(vrf_name(Some("BLUE.inet.0")), "BLUE");
        assert_eq!(vrf_name(Some("BLUE")), "BLUE");
    }

    #[test]
    fn protocol_words() {
        assert_eq!(proto_word("C"), "connected");
        assert_eq!(proto_word("O IA"), "ospf");
        assert_eq!(proto_word("B"), "bgp");
        assert_eq!(proto_word("S*"), "static");
        assert_eq!(proto_word("ospf-2"), "ospf-2");
        // NX-OS `am` is a host learned by ARP, not the device's own address.
        assert_eq!(proto_word("am"), "am");
        assert_eq!(proto_word("L"), "local");
    }

    /// `default`, and Windows' on-link `0.0.0.0` next hop.
    #[test]
    fn a_default_written_as_a_word_and_an_unspecified_next_hop() {
        let row = |cols: &[(&str, &str)]| Row {
            command: "x".into(),
            columns: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: Default::default(),
            at: None,
        };
        let d = DeviceIn {
            device_id: "h".into(),
            tables: [(
                "route".to_string(),
                vec![
                    row(&[
                        ("prefix", "default"),
                        ("next_hop", "192.0.2.1"),
                        ("interface", "eth0"),
                    ]),
                    row(&[
                        ("prefix", "192.0.2.0/24"),
                        ("next_hop", "0.0.0.0"),
                        ("interface", "Ethernet0"),
                    ]),
                ],
            )]
            .into(),
            ..Default::default()
        };
        let mut b = Box_::default();
        read_routes(&d, &mut b);
        assert_eq!(b.routes[0].net.to_string(), "0.0.0.0/0");
        assert_eq!(
            b.routes[1].next_hops,
            vec![NextHop {
                ip: None,
                iface: Some("Ethernet0".into()),
                vrf: None
            }]
        );
    }

    /// An address and a service may share a name: PAN-OS and FortiOS
    /// keep them apart, and so must the model. Told apart by `kind` where
    /// the reader gave one, else by the step that listed the object.
    #[test]
    fn an_address_and_a_service_of_one_name_stay_apart() {
        let row = |command: &str, cols: &[(&str, &str)]| Row {
            command: command.into(),
            columns: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: Default::default(),
            at: None,
        };
        let device = |objects: Vec<Row>, name: &str| DeviceIn {
            device_id: "fw".into(),
            tables: [
                (
                    "fw_policy".to_string(),
                    vec![row(
                        "policy",
                        &[
                            ("name", "r1"),
                            ("src_addr", "any"),
                            ("dst_addr", name),
                            ("services", name),
                            ("action", "allow"),
                        ],
                    )],
                ),
                ("fw_object".to_string(), objects),
            ]
            .into(),
            ..Default::default()
        };
        // With the kind the reader gave.
        let b = Box_::of_device(&device(
            vec![
                row(
                    "show_config_running",
                    &[("name", "WEB"), ("kind", "address"), ("host", "192.0.2.10")],
                ),
                row(
                    "show_config_running",
                    &[
                        ("name", "WEB"),
                        ("kind", "service"),
                        ("protocol", "tcp"),
                        ("port_op", "eq"),
                        ("port_start", "8080"),
                    ],
                ),
            ],
            "WEB",
        ));
        assert_eq!(
            (b.fw[0].dst_addr.clone(), b.fw[0].services.clone()),
            (vec!["192.0.2.10".to_string()], vec!["tcp/8080".to_string()])
        );
        assert_eq!(
            b.fw[0].object_commands,
            vec!["show_config_running".to_string()]
        );
        // Without one, by the step: an ASA lists its network and service objects apart.
        let b = Box_::of_device(&device(
            vec![
                row(
                    "show_running_config_object_network",
                    &[("name", "APP"), ("host", "192.0.2.20")],
                ),
                row(
                    "show_running_config_object_service",
                    &[
                        ("name", "APP"),
                        ("protocol", "tcp"),
                        ("port_op", "eq"),
                        ("port_start", "8443"),
                    ],
                ),
            ],
            "APP",
        ));
        assert_eq!(
            (b.fw[0].dst_addr.clone(), b.fw[0].services.clone()),
            (vec!["192.0.2.20".to_string()], vec!["tcp/8443".to_string()])
        );
        assert_eq!(
            b.fw[0].object_commands,
            vec![
                "show_running_config_object_network".to_string(),
                "show_running_config_object_service".to_string()
            ]
        );
    }

    /// PAN-OS keeps an object of one name in `shared` and in each virtual
    /// system apart: the virtual system's overrides the shared one for its
    /// own rules. The rows do not say which virtual system a rule is in,
    /// so a name defined differently in two places is not resolved to the
    /// union of both: it is left as written, which decides nothing.
    #[test]
    fn a_pan_os_object_of_one_name_in_two_scopes_is_not_merged() {
        let row = |cols: &[(&str, &str)], scope: &str| Row {
            command: "show_config_running".into(),
            columns: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: [(
                "scope".to_string(),
                serde_json::Value::String(scope.to_string()),
            )]
            .into_iter()
            .collect(),
            at: None,
        };
        let device = |objects: Vec<Row>| DeviceIn {
            device_id: "pa".into(),
            tables: [
                (
                    "fw_policy".to_string(),
                    vec![Row {
                        command: "policy".into(),
                        columns: [
                            ("name", "r1"),
                            ("src_addr", "any"),
                            ("dst_addr", "WEB"),
                            ("services", "tcp/443"),
                            ("action", "allow"),
                        ]
                        .iter()
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .collect(),
                        extra: Default::default(),
                        at: None,
                    }],
                ),
                ("fw_object".to_string(), objects),
            ]
            .into(),
            ..Default::default()
        };
        let shared = row(
            &[("name", "WEB"), ("kind", "address"), ("host", "10.0.1.10")],
            "shared",
        );
        let vsys1 = row(
            &[("name", "WEB"), ("kind", "address"), ("host", "10.0.9.9")],
            "vsys1",
        );
        let vsys2 = row(
            &[("name", "WEB"), ("kind", "address"), ("host", "10.0.8.8")],
            "vsys2",
        );
        for objects in [
            vec![shared.clone(), vsys1.clone()],
            vec![vsys1.clone(), vsys2],
        ] {
            let b = Box_::of_device(&device(objects.clone()));
            assert!(
                !b.fw[0]
                    .dst_addr
                    .iter()
                    .any(|a| a == "10.0.1.10" || a == "10.0.8.8"),
                "{:?} from {objects:#?}",
                b.fw[0].dst_addr
            );
            assert_eq!(b.fw[0].dst_addr, vec!["WEB".to_string()]);
        }
        // Defined once, or the same in every scope: resolved.
        let b = Box_::of_device(&device(vec![vsys1.clone()]));
        assert_eq!(b.fw[0].dst_addr, vec!["10.0.9.9".to_string()]);
        let mut again = vsys1.clone();
        again
            .extra
            .insert("scope".into(), serde_json::Value::String("shared".into()));
        let b = Box_::of_device(&device(vec![again, vsys1]));
        assert_eq!(b.fw[0].dst_addr, vec!["10.0.9.9".to_string()]);
    }

    /// A service object's source port is part of what it stands for:
    /// PAN-OS writes it beside the destination port, an ASA's template as
    /// its own operator and ports.
    #[test]
    fn a_service_object_keeps_its_source_port() {
        let row = |command: &str, cols: &[(&str, &str)], extra: &[(&str, &str)]| Row {
            command: command.into(),
            columns: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: extra
                .iter()
                .map(|(k, v)| (k.to_string(), serde_json::Value::String(v.to_string())))
                .collect(),
            at: None,
        };
        let d = DeviceIn {
            device_id: "fw".into(),
            tables: [
                (
                    "fw_policy".to_string(),
                    vec![row(
                        "policy",
                        &[
                            ("name", "r1"),
                            ("services", "SYSLOG-TLS, NTP-PINNED, HIGH-TO-WEB"),
                            ("action", "allow"),
                        ],
                        &[],
                    )],
                ),
                (
                    "fw_object".to_string(),
                    vec![
                        row(
                            "show_config_running",
                            &[
                                ("name", "SYSLOG-TLS"),
                                ("kind", "service"),
                                ("protocol", "tcp"),
                                ("port_op", "eq"),
                                ("port_start", "6514"),
                            ],
                            &[("source_port", "514")],
                        ),
                        row(
                            "show_running_config_object_service",
                            &[
                                ("name", "NTP-PINNED"),
                                ("protocol", "udp"),
                                ("port_op", "eq"),
                                ("port_start", "123"),
                            ],
                            &[("src_operator", "eq"), ("src_port_start", "123")],
                        ),
                        row(
                            "show_running_config_object_service",
                            &[("name", "HIGH-TO-WEB"), ("protocol", "tcp")],
                            &[
                                ("src_operator", "range"),
                                ("src_port_start", "1024"),
                                ("src_port_end", "65535"),
                            ],
                        ),
                    ],
                ),
            ]
            .into(),
            ..Default::default()
        };
        let b = Box_::of_device(&d);
        assert_eq!(
            b.fw[0].services,
            vec![
                "tcp/6514 source 514".to_string(),
                "udp/123 source eq 123".to_string(),
                "tcp source range 1024 65535".to_string()
            ]
        );
    }

    #[test]
    fn a_trunk_list_holds_its_vlans_and_ranges() {
        assert!(vlan_listed("10,20,30-32", "31"));
        assert!(vlan_listed("10,20,30-32", "VLAN0020"));
        assert!(!vlan_listed("10,20,30-32", "33"));
        assert!(vlan_listed("all", "99"));
        assert!(!vlan_listed("none", "1"));
    }

    #[test]
    fn vlans_as_numbers() {
        assert_eq!(vlan_word("VLAN0040"), "40");
        assert_eq!(vlan_word("40"), "40");
        assert_eq!(vlan_word("vlan 7"), "7");
        assert_eq!(vlan_word("0"), "0");
    }

    #[test]
    fn a_disabled_rule_is_off_and_an_absent_column_is_on() {
        assert!(enabled(None));
        assert!(enabled(Some("enable")));
        assert!(enabled(Some("yes")));
        assert!(!enabled(Some("disable")));
        assert!(!enabled(Some("no")));
        assert!(!enabled(Some("disabled: maybe")));
    }

    #[test]
    fn a_next_hop_is_resolved_in_its_own_vrf_first() {
        // PE-A and PE-B both hold 10.1.1.1 — one in VRF CUST-A, the
        // other in CUST-B. The table the lookup happens in picks the box.
        let mut net = Net::default();
        net.boxes.push(Box_ {
            name: "PE-A".into(),
            ..Default::default()
        });
        net.boxes.push(Box_ {
            name: "PE-B".into(),
            ..Default::default()
        });
        let ip: IpAddr = "10.1.1.1".parse().unwrap();
        net.by_ip.insert(ip, 0);
        net.by_ip_vrf.insert(("CUST-A".into(), ip), 0);
        net.by_ip_vrf.insert(("CUST-B".into(), ip), 1);
        assert_eq!(net.box_at("CUST-A", ip), Some(0));
        assert_eq!(net.box_at("CUST-B", ip), Some(1));
        // A VRF nobody holds it in falls back to the global table, then anywhere.
        assert_eq!(net.box_at("CUST-C", ip), Some(0));
    }
}
