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
            // A number or a dotted mask; a mask is an IPv4 one.
            Some(l) => corelens_topology::identity::prefix_len(l)
                .filter(|len| *len <= w && (ip.is_ipv4() || l.parse::<Ipv4Addr>().is_err()))?,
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
    /// The step whose reply first gave the address.
    pub command: String,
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
    // NX-OS names the process with the protocol: `ospf-UNDERLAY`, `bgp-65001`.
    let first = match first.split_once('-') {
        Some((p, tag))
            if !tag.is_empty() && matches!(p, "ospf" | "bgp" | "eigrp" | "isis" | "rip") =>
        {
            p
        }
        _ => first,
    };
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
    /// An SD-WAN rule among a FortiGate's policy routes: its number and
    /// name as the kernel's list gives them (`vwl_service=1(Internet)`).
    pub sdwan: Option<(String, String)>,
    /// The applications an SD-WAN rule is for, by name. It is for no other
    /// flow, and no address or port says that a flow is one.
    pub application: Option<String>,
    /// A route-map entry, by the route-map's name. `show route-map` lists
    /// every route-map the device has, and most of them filter or mark
    /// routes; one steers packets only where `ip policy route-map` applies
    /// it to an interface.
    pub route_map: Option<String>,
    /// Whether a route-map entry sets a next hop, an interface or a VRF.
    pub steers: bool,
    pub command: String,
}

/// A FortiGate's SD-WAN as its configuration gives it.
#[derive(Debug, Clone, Default)]
pub struct Sdwan {
    /// Member interface (port key) → the gateway set on it, where one is.
    pub members: BTreeMap<String, Option<IpAddr>>,
    /// Rule number → what its route check is set to. Empty where the
    /// configuration holds no rule or was not read.
    pub rules: BTreeMap<String, SdwanRule>,
}

/// The two settings that change when an SD-WAN rule applies, both off
/// unless set (FortiOS CLI reference, `config system sdwan`, `config
/// service`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SdwanRule {
    /// `set default enable`: the rule is asked whichever way the best
    /// route goes.
    pub any_route: bool,
    /// `set gateway enable`: a member is used by its own gateway, with no
    /// route to the destination asked for.
    pub by_gateway: bool,
}

/// A VXLAN segment as the device lists it: a VLAN's, or a VRF's.
#[derive(Debug, Clone, PartialEq)]
pub struct Vni {
    pub vni: String,
    pub vlan: Option<String>,
    pub vrf: Option<String>,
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
    /// The address the device printed beside the interface a source is
    /// translated to (PAN-OS `src: ethernet1/1 203.0.113.10 (…)`).
    pub trans_src_ip: Option<IpAddr>,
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
    /// Route-maps and where the device applies them to packets.
    pub route_maps: crate::route_map::RouteMaps,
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
    /// A FortiGate's SD-WAN zones' members and rules.
    pub sdwan: Sdwan,
    /// The VXLAN segments the device has, VLANs' and VRFs'.
    pub vnis: Vec<Vni>,
    /// The device's VXLAN interface, as it writes it (`nve1`).
    pub vtep_iface: Option<String>,
    /// The device's own word for its part in an HA pair of firewalls when
    /// it is the one not forwarding: `secondary`, `standby ready`,
    /// `passive`.
    pub standby: Option<String>,
    /// The members its HA status lists, itself among them: serials, names
    /// (as `name_key` writes them) and management addresses.
    pub ha_members: BTreeSet<String>,
    pub serials: BTreeSet<String>,
    /// The commands for its routes that it answered and nothing was read
    /// from: its table is missing for that, not because it was not reached.
    pub unread_routes: Vec<String>,
    /// The default gateway a switch that does not route is set with, and
    /// the command whose reply says so.
    pub gateway: Option<(IpAddr, String)>,
    /// (step, VRF) → the command as it was sent, where the run kept it: a
    /// step's id is no command, and one asked once in each VRF was sent once
    /// in each.
    pub sent: BTreeMap<(String, String), String>,
    /// The box's ports by every name its tables write them by.
    pub port_names: Vec<corelens_topology::links::PortNames>,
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

    /// An address of this box on an interface, for a source address, under
    /// whichever of its names the interface is asked for by.
    pub fn address_on(&self, iface: &str) -> Option<IpAddr> {
        let names = self.port_keys(iface);
        self.addrs
            .iter()
            .find(|a| a.iface.as_deref().is_some_and(|i| names.contains(&key(i))))
            .map(|a| a.ip)
    }

    /// The command behind rows of `step` (as a route or an address holds it)
    /// in a VRF, as it was typed; its id's words where the run kept no more.
    pub fn command_sent(&self, step: &str, vrf: &str) -> String {
        let step = step.strip_prefix("fib:").unwrap_or(step);
        self.sent
            .get(&(step.to_string(), vrf.to_string()))
            .or_else(|| {
                self.sent
                    .iter()
                    .find(|((s, _), _)| s == step)
                    .map(|(_, c)| c)
            })
            .cloned()
            .unwrap_or_else(|| step.replace('_', " "))
    }

    /// Whether two names are one port of this box: the same name, or an
    /// ASA's interface and its `nameif`.
    pub fn same_port(&self, a: &str, b: &str) -> bool {
        key(a) == key(b) || self.port_keys(a).contains(&key(b))
    }

    /// Whether the device reports a port down, under any of its names.
    pub fn port_is_down(&self, port: &str) -> bool {
        self.port_keys(port)
            .iter()
            .any(|k| self.down_ifaces.contains(k))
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

    /// Whether the device's own tables say a port does not carry a VLAN:
    /// a trunk whose allowed list leaves it out, or an access port in
    /// another. A trunk is not in the VLAN table's port lists on the
    /// systems that list access ports there, so its absence from one says
    /// nothing.
    pub fn port_outside_vlan(&self, port: &str, vlan: &str) -> bool {
        self.vlan_ports.contains_key(vlan) && self.carries(port, vlan) == Some(false)
    }

    /// The VRF a routed VXLAN segment carries, by its VNI.
    pub fn vrf_of_vni(&self, vni: &str) -> Option<&str> {
        self.vnis
            .iter()
            .find(|v| v.vni == vni)
            .and_then(|v| v.vrf.as_deref())
    }

    /// The VNI that carries a VRF between VTEPs.
    pub fn vni_of_vrf(&self, vrf: &str) -> Option<&str> {
        self.vnis
            .iter()
            .find(|v| v.vrf.as_deref() == Some(vrf))
            .map(|v| v.vni.as_str())
    }

    /// The VLAN a frame of `vlan` here is in on another VTEP: the one its
    /// VNI is mapped to there. The same number where either end's mapping
    /// was not collected.
    pub fn vlan_across(&self, vlan: &str, far: &Box_) -> String {
        self.vnis
            .iter()
            .find(|v| v.vlan.as_deref() == Some(vlan))
            .and_then(|v| far.vnis.iter().find(|f| f.vni == v.vni))
            .and_then(|f| f.vlan.clone())
            .unwrap_or_else(|| vlan.to_string())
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

    /// Every key one port goes by on this box: its own, the one of the name
    /// its interface table and its cables have for it (a Comware MAC table
    /// writes `XGE1/0/1` for `Ten-GigabitEthernet1/0/1`), and on an ASA both
    /// the interface and its `nameif`, since the routes and ARP entries
    /// name the port by its `nameif` and the interface table by its name.
    pub fn port_keys(&self, port: &str) -> BTreeSet<String> {
        let k = key(port);
        let mut out = BTreeSet::from([k.clone()]);
        out.extend(
            self.port_names
                .iter()
                .filter_map(|n| n.named(port))
                .map(|n| key(&n)),
        );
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

    /// The tunnel an interface is. An IPsec tunnel set up by a crypto map is
    /// listed under the port its packets leave by, which stays the port it
    /// is: only what the map picks goes into the tunnel, and the rest goes
    /// to the route's next hop.
    pub fn is_tunnel_iface(&self, iface: &str) -> Option<&Tunnel> {
        let k = key(iface);
        self.tunnels
            .iter()
            .find(|t| key(&t.name) == k && !self.is_own_outer_port(t))
    }

    /// Whether a tunnel is listed under the port that carries it: the one
    /// port whose own address is the tunnel's near end. A tunnel interface
    /// has an address of its own, or shares that of the port it borrows it
    /// from.
    fn is_own_outer_port(&self, t: &Tunnel) -> bool {
        let Some(local) = t.local_ip else {
            return false;
        };
        let names = self.port_keys(&t.name);
        let mut on = self
            .addrs
            .iter()
            .filter(|a| a.ip == local)
            .filter_map(|a| a.iface.as_deref())
            .peekable();
        on.peek().is_some() && on.all(|i| names.contains(&key(i)))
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

/// A port range as its ports: NX-OS writes a VLAN's ports as
/// `Ethernet1/5-48`. Anything else is one port, as it is written.
fn port_range(p: &str) -> Vec<String> {
    let one = || vec![p.to_string()];
    let Some((from, last)) = p.rsplit_once('-') else {
        return one();
    };
    let head = from.trim_end_matches(|c: char| c.is_ascii_digit());
    let (Ok(a), Ok(z)) = (from[head.len()..].parse::<u16>(), last.parse::<u16>()) else {
        return one();
    };
    // A range of ports ends in a slot and a number, and runs upward.
    if !head.ends_with('/') || z < a {
        return one();
    }
    (a..=z).map(|n| format!("{head}{n}")).collect()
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
            b.serials = node.serials.clone();
            b.standby = mine
                .iter()
                .find_map(|d| standby_role(d, &node.name, &node.serials));
            let idx = net.boxes.len();
            // A link-local address is on every router's every link; it names
            // no device and is resolved on the link it is on.
            for a in b.addrs.iter().filter(|a| !link_local(a.ip)) {
                // The members of an HA pair hold the same addresses, and
                // the one that forwards answers for them.
                let holds = |i: usize| {
                    b.standby.is_none() && net.boxes.get(i).is_some_and(|x| x.standby.is_some())
                };
                if net.by_ip.get(&a.ip).is_none_or(|i| holds(*i)) {
                    net.by_ip.insert(a.ip, idx);
                }
                let k = (a.vrf.clone(), a.ip);
                if net.by_ip_vrf.get(&k).is_none_or(|i| holds(*i)) {
                    net.by_ip_vrf.insert(k, idx);
                }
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
        // The way out of a default route is where the routes already lead
        // and no cable anyone heard: a path leaves by its route, as before.
        for l in graph.links.iter().filter(|l| l.kind.is_cable()) {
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

    /// The other member of a box's HA pair in this collection, for one that
    /// is on standby: the box that forwards for the pair.
    pub fn active_of(&self, b: usize) -> Option<usize> {
        let me = &self.boxes[b];
        me.standby.as_ref()?;
        self.boxes
            .iter()
            .enumerate()
            .position(|(i, x)| i != b && x.standby.is_none() && self.pair(b, i))
    }

    /// The standby member of a box's HA pair in this collection.
    pub fn standby_of(&self, b: usize) -> Option<usize> {
        if self.boxes[b].standby.is_some() {
            return None;
        }
        (0..self.boxes.len()).find(|&i| self.boxes[i].standby.is_some() && self.pair(b, i))
    }

    /// Whether two boxes are the two members of one HA pair: one names the
    /// other in its HA status, and both have an interface of one name on
    /// one subnet (two contexts of a pair's units name each other's units,
    /// and only the same context's are on the same subnets).
    fn pair(&self, a: usize, b: usize) -> bool {
        let (x, y) = (&self.boxes[a], &self.boxes[b]);
        let names = |x: &Box_, y: &Box_| {
            x.ha_members.contains(&name_key(&y.name))
                || y.serials.iter().any(|s| x.ha_members.contains(s))
                || y.addrs
                    .iter()
                    .any(|a| x.ha_members.contains(&a.ip.to_string()))
        };
        let beside = x.addrs.iter().filter(|p| !link_local(p.ip)).any(|p| {
            p.iface.is_some()
                && y.addrs.iter().any(|q| {
                    q.iface.as_deref().map(key) == p.iface.as_deref().map(key)
                        && (q.ip == p.ip || p.subnet().is_some_and(|s| s.contains(q.ip)))
                })
        });
        x.os == y.os && beside && (names(x, y) || names(y, x))
    }

    /// Where a MAC is plugged in, when a layer-2 path from a gateway found
    /// it no further than the gateway's own port. A firewall's VLAN
    /// interface is on no cable and a router keeps no MAC table: the one
    /// switch that learned the MAC on a port with no collected device
    /// behind it has it. Where none or several did, the port found.
    pub fn plugged(&self, found: (usize, String), m: &str) -> (usize, String) {
        if !self.boxes[found.0].macs.is_empty() {
            return found;
        }
        let mut at = self.boxes.iter().enumerate().filter_map(|(i, b)| {
            let e = b
                .macs
                .iter()
                .find(|e| e.mac == m && e.vtep.is_none() && !is_vtep_iface(&e.iface))?;
            self.across(i, &e.iface)
                .is_none_or(|(n, _)| !self.by_node.contains_key(&n))
                .then(|| (i, e.iface.clone()))
        });
        match (at.next(), at.next()) {
            (Some(one), None) => one,
            _ => found,
        }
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
        let names = self.boxes[b].port_keys(port);
        for c in &self.cables {
            if &c.a == me {
                if let Some(i) = c.a_ports.iter().position(|(p, _)| names.contains(p)) {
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
                if let Some(i) = c.b_ports.iter().position(|(p, _)| names.contains(p)) {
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
    b.port_names
        .push(corelens_topology::links::PortNames::of(d));
    for (t, rows) in &d.tables {
        if !rows.is_empty() {
            b.has.insert(t.clone());
        }
    }
    for r in d.tables.values().flatten() {
        if let Some(cmd) = opt(r, "_cmd") {
            b.sent
                .entry((r.command.clone(), vrf_name(r.get("vrf"))))
                .or_insert(cmd);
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
            set.extend(ports.iter().flat_map(|p| port_range(p)).map(|p| key(&p)));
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
        match b.addrs.iter_mut().find(|x| x.ip == a && x.vrf == vrf) {
            // Seen before: a later reply may say what the first left out,
            // as `show interfaces` gives the prefix length that the brief
            // table has no column for.
            Some(seen) => {
                seen.len = seen.len.or(len);
                if seen.iface.is_none() {
                    seen.iface = iface;
                }
            }
            None => b.addrs.push(Addr {
                ip: a,
                len,
                iface,
                vrf,
                command: r.command.clone(),
            }),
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
                command: r.command.clone(),
            })
        })
        .collect();
    b.addrs.extend(owned);
    b.gateway = corelens_topology::identity::stated_gateway(d)
        .map(|(ip, step)| (ip, b.command_sent(step, "default")));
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
        read_sdwan(r, &mut b.sdwan);
        let ports = b.zones.entry(z).or_default();
        for i in r.list("interfaces") {
            ports.insert(key(&i));
        }
    }
    for r in firewall_ha(d) {
        b.ha_members.extend(
            r.get("serial")
                .map(|s| s.trim().to_ascii_uppercase())
                .into_iter()
                .chain(r.get("member").map(name_key))
                .chain(["mgmt_ip", "addresses"].iter().flat_map(|k| {
                    r.extra
                        .get(*k)
                        .and_then(|v| v.as_str())
                        .map(split_list)
                        .unwrap_or_default()
                }))
                .filter(|v| !v.is_empty() && !matches!(v.as_str(), "local" | "peer")),
        );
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
    let maps = crate::route_map::RouteMaps::read(d);
    if maps.applied.is_some() {
        b.route_maps = maps;
    }
    for r in d.rows("policy_route") {
        let said = |k: &str| {
            r.extra
                .get(k)
                .and_then(|v| v.as_str())
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        // Where a route-map is applied, or that none is: no route of its own.
        if said("applies").is_some() || said("applied").is_some() {
            continue;
        }
        // A policy route switched off in a FortiGate's configuration.
        if !enabled(said("status").as_deref()) {
            continue;
        }
        let route_map = r
            .command
            .contains("route_map")
            .then(|| said("name").or_else(|| opt(r, "seq")))
            .flatten()
            .filter(|_| opt(r, "in_if").is_none());
        b.pbr.push(PolicyRoute {
            sdwan: (said("kind").as_deref() == Some("sdwan")).then(|| {
                (
                    said("service_id").unwrap_or_default(),
                    said("name").unwrap_or_default(),
                )
            }),
            steers: r
                .extra
                .iter()
                .filter(|(k, _)| k.contains("set"))
                .any(|(_, v)| sets_a_way(v)),
            route_map,
            application: said("application"),
            seq: opt(r, "seq").unwrap_or_default(),
            in_if: opt(r, "in_if"),
            src: opt(r, "src"),
            dst: opt(r, "dst"),
            proto: opt(r, "proto"),
            port: opt(r, "port"),
            // `0.0.0.0` is FortiOS's word for no gateway set.
            next_hop: r
                .get("action_nh")
                .and_then(ip)
                .filter(|a| !a.is_unspecified()),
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
            trans_src_ip: r
                .extra
                .get("translate_to")
                .and_then(|v| v.as_str())
                .and_then(|v| v.trim().strip_prefix("src:"))
                .and_then(|v| v.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok()),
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
        if let Some(v) = vni_of(r, &name) {
            if b.vtep_iface.is_none() {
                b.vtep_iface = r
                    .extra
                    .get("if_name")
                    .and_then(|v| v.as_str())
                    .filter(|i| is_vtep_iface(i))
                    .map(str::to_string);
            }
            if !b.vnis.contains(&v) {
                b.vnis.push(v);
            }
        }
        let down = r.get("state").map(is_down).unwrap_or(false);
        // PAN-OS names an IPsec tunnel apart from the interface routes
        // leave by (`tunnel.1`), which its `show vpn flow` gives beside it.
        let name = r
            .extra
            .get("tunnel_interface")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|i| !i.is_empty())
            .map(str::to_string)
            .unwrap_or(name);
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
    // A forwarding table calls a prefix attached that a route sends out of
    // an interface with no next hop: a static route into a tunnel. The
    // routing table says which it is, and only its connected prefixes are
    // the device's own subnets.
    for f in fib.iter_mut().filter(|f| f.is_connected()) {
        let mut same = routes
            .iter()
            .filter(|r| r.vrf == f.vrf && r.net == f.net && !r.proto.trim().is_empty())
            .peekable();
        if same.peek().is_some() && !same.any(|r| r.is_connected()) {
            let by = routes
                .iter()
                .filter(|r| r.vrf == f.vrf && r.net == f.net && !r.proto.trim().is_empty())
                .min_by_key(|r| r.ad.unwrap_or(u32::MAX));
            if let Some(by) = by {
                f.proto = by.proto.clone();
                f.ad = f.ad.or(by.ad);
                f.metric = f.metric.or(by.metric);
            }
        }
    }
    b.routes = routes;
    b.fib = fib;
}

/// A FortiGate's SD-WAN members, their gateways and its rules' route
/// checks, from the zone rows its SD-WAN configuration is read into.
fn read_sdwan(r: &Row, s: &mut Sdwan) {
    let Some(gateways) = r.extra.get("sdwan_members").and_then(|v| v.as_object()) else {
        return;
    };
    for (i, g) in gateways {
        let g = g.as_str().and_then(ip).filter(|a| !a.is_unspecified());
        s.members.insert(key(i), g);
    }
    for rule in r
        .extra
        .get("sdwan_rules")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let on = |k: &str| {
            rule.get(k)
                .and_then(|v| v.as_str())
                .is_some_and(|v| v.eq_ignore_ascii_case("enable"))
        };
        let Some(id) = rule.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        s.rules.insert(
            id.to_string(),
            SdwanRule {
                any_route: on("default"),
                by_gateway: on("gateway"),
            },
        );
    }
}

/// Whether a route-map's set clauses choose where a packet goes: a next
/// hop, an interface or a VRF, in the words the vendors print them.
fn sets_a_way(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::String(s) => {
            let s = s.to_ascii_lowercase();
            s.contains("next-hop")
                || s.contains("next hop")
                || s.trim_start().starts_with("interface")
                || s.contains("default interface")
                || s.trim_start().starts_with("vrf")
                || s.trim_start().starts_with("global")
        }
        serde_json::Value::Array(a) => a.iter().any(sets_a_way),
        serde_json::Value::Object(o) => o.values().any(sets_a_way),
        _ => false,
    }
}

/// A tunnel row that is a VXLAN segment: NX-OS's `L2 [100]`, a VLAN's, and
/// `L3 [ERP]`, a VRF's.
fn vni_of(r: &Row, name: &str) -> Option<Vni> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let kind = r.get("kind")?.trim();
    let within = |k: &str| {
        kind.strip_prefix(k)
            .and_then(|x| x.trim().strip_prefix('['))
            .and_then(|x| x.strip_suffix(']'))
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
    };
    let (vlan, vrf) = (within("L2"), within("L3"));
    (vlan.is_some() || vrf.is_some()).then(|| Vni {
        vni: name.to_string(),
        vlan,
        vrf: vrf.map(|v| vrf_name(Some(&v))),
    })
}

/// The rows of a firewall's own HA status: a FortiGate's, an ASA's or an
/// FTD's failover, a Palo Alto's. A vPC, MLAG or VSX member, whose two sides
/// both forward, and a stack's standby supervisor are none of these.
fn firewall_ha(d: &DeviceIn) -> impl Iterator<Item = &Row> {
    d.rows("ha_pair").iter().filter(|r| {
        ["ha_status", "failover", "high_availability_state"]
            .iter()
            .any(|c| r.command.contains(c))
            && r.get("kind") != Some("heartbeat")
    })
}

/// The word a firewall uses for itself when it is the member of its HA pair
/// that does not forward: a FortiGate's `Secondary` (in an active-active
/// cluster too, where the primary answers for the cluster's addresses), an
/// ASA's or FTD's `Standby Ready`, a Palo Alto's `passive`.
fn standby_role(d: &DeviceIn, name: &str, serials: &BTreeSet<String>) -> Option<String> {
    let rows: Vec<&Row> = firewall_ha(d).collect();
    let named = |r: &&&Row| {
        r.get("member") == Some("local")
            || r.get("serial")
                .is_some_and(|s| serials.contains(&s.trim().to_ascii_uppercase()))
            || r.get("member")
                .is_some_and(|m| name_key(m) == name_key(name))
    };
    // An ASA's reply gives the unit it came from first.
    let own = rows
        .iter()
        .find(named)
        .or_else(|| rows.first().filter(|r| r.command.contains("failover")))?;
    let role = own.get("role")?.trim().to_ascii_lowercase();
    ["secondary", "slave", "standby", "passive"]
        .iter()
        .any(|w| role.starts_with(w))
        .then_some(role)
}

fn read_route_table(d: &DeviceIn, table: &str, into: &mut Vec<RouteEntry>) {
    for r in d.rows(table) {
        let Some(p) = r.get("prefix") else { continue };
        // Iproute2 writes the default route as `default`, as did the esxcli
        // reads of earlier versions, whose rows a stored run keeps.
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
            // A group is the list of what its members stand for.
            if let Some(v) = f.clone() {
                let e = expand(std::slice::from_ref(&v), ObjectClass::Address, &objects);
                if !e.is_empty() {
                    *f = Some(e.join(", "));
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
        // The process tag NX-OS prints beside it is not the protocol's name.
        assert_eq!(proto_word("ospf-2"), "ospf");
        assert_eq!(proto_word("bgp-65001"), "bgp");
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
