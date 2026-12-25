//! From a touched object to what rests on it in the run: the far end of
//! its cables, the adjacencies over it, the routes through it, the
//! prefixes it withdraws, its FHRP group, its trunks' far ends, its
//! bindings. Every port is joined through `ifname::key`, so `Twe1/1/1` and
//! `TwentyFiveGigE1/1/1` are one port.

use std::collections::BTreeSet;

use corelens_topology::diff::fact_key;
use corelens_topology::identity::name_key;
use corelens_topology::ifname::key as port_key;
use corelens_topology::Row;

use crate::model::*;

/// The platforms whose tables the joins here are written for: IOS-style
/// interface names, `show ip route`'s rows (a connected route coded `C`,
/// one row per next hop with its own interface, the prefix and its length
/// apart, the global table without a VRF), and an adjacency's interface on
/// its row. NX-OS and EOS put a route's next hops in one row and its
/// length in the prefix, and AOS-CX names no interface for a route, so on
/// those the routes over a port cannot be read and the platform is not
/// mapped. ASA is mapped for what its change mapper names, its access
/// lists as policies, whose rows and bindings are its own tables.
const MAPPED: &[&str] = &["cisco_ios", "cisco_xe", "cisco_asa"];

/// The column that names the port a row is about, per table.
const PORT_COLUMN: &[(&str, &str)] = &[
    ("interface", "name"),
    ("ip_address", "interface"),
    ("neighbor", "local_if"),
    ("routing_neighbor", "local_if"),
    ("stp", "interface"),
    ("trunk", "interface"),
    ("mac_table", "interface"),
    ("arp", "interface"),
    ("fhrp", "interface"),
    ("route", "interface"),
    ("fw_binding", "interface"),
];

/// Route protocols that are the device's own: connected and local.
fn is_connected(r: &Row) -> bool {
    matches!(
        r.get("proto").map(str::to_ascii_uppercase).as_deref(),
        Some("C" | "L" | "CONNECTED" | "LOCAL" | "DIRECT")
    )
}

/// A connected subnet, not the device's own address in it (`L`).
fn is_subnet(r: &Row) -> bool {
    r.get("proto").is_some_and(|p| p.eq_ignore_ascii_case("C"))
}

/// A routing neighbour row that is an adjacency, not one of the device's
/// own interfaces in the protocol (`show ip ospf interface brief` feeds
/// both).
fn is_adjacency(r: &Row) -> bool {
    r.get("neighbor_id").is_some()
}

fn same_port(a: &str, b: &str) -> bool {
    port_key(a) == port_key(b)
}

/// The tables an object's dependents are read from, which its platform must be able to fill.
fn needs(object: &Object) -> &'static [&'static str] {
    match object {
        Object::Interface { .. } | Object::InterfaceRange { .. } | Object::Lag { .. } => {
            &["interface"]
        }
        Object::Vlan { .. } => &["vlan"],
        Object::TrunkVlan { .. } => &["trunk"],
        Object::Route { .. } => &["route"],
        Object::RoutingProcess { .. } => &["routing_neighbor"],
        Object::Acl { .. } => &["acl", "fw_binding"],
        Object::Policy { .. } => &["fw_policy"],
        Object::NatRule { .. } => &["nat_rule"],
        Object::FhrpGroup { .. } => &["fhrp"],
        Object::Vrf { .. } => &["vrf"],
        Object::ManagementPlane => &[],
    }
}

/// Every table the walk reads on the touched device for an object: beside
/// those its platform must fill, those a dependent on another device is
/// found through.
fn reads(object: &Object) -> &'static [&'static str] {
    match object {
        Object::Interface { .. } | Object::InterfaceRange { .. } | Object::Lag { .. } => &[
            "interface",
            "neighbor",
            "routing_neighbor",
            "route",
            "ip_address",
            "fhrp",
            "lag",
        ],
        Object::Vlan { .. } | Object::TrunkVlan { .. } => &["vlan", "trunk"],
        Object::Route { .. } => &["route"],
        Object::RoutingProcess { .. } => &["routing_neighbor", "route"],
        Object::Acl { .. } => &["acl", "fw_binding"],
        Object::Policy { .. } => &["fw_policy", "fw_binding"],
        Object::NatRule { .. } => &["nat_rule"],
        Object::FhrpGroup { .. } => &["fhrp"],
        Object::Vrf { .. } => &["vrf"],
        Object::ManagementPlane => &[],
    }
}

/// The tables read at the far end of a cable on a touched port: its
/// neighbour row, its adjacencies and the port itself.
const FAR_END_READS: &[&str] = &["neighbor", "routing_neighbor", "interface"];

/// What depends on each touched object in the run, or why that cannot be
/// said. Reads only the run: no device is contacted.
pub fn assess(run: Option<&Run>, touched: &[Touched]) -> Vec<Assessment> {
    touched
        .iter()
        .map(|t| Assessment {
            touched: t.clone(),
            impact: impact(run, t),
        })
        .collect()
}

fn impact(run: Option<&Run>, t: &Touched) -> Impact {
    let Some(run) = run else {
        return Impact::Unknown(Unknown::NoRun);
    };
    let Some(device) = run.device(&t.device) else {
        return Impact::Unknown(Unknown::NotInRun);
    };
    if !device.os.as_deref().is_some_and(|os| MAPPED.contains(&os)) {
        return Impact::Unknown(Unknown::NotMapped);
    }
    if let Some(table) = needs(&t.object)
        .iter()
        .find(|n| !device.feeds.contains(**n))
    {
        return Impact::Unknown(Unknown::NotCollected {
            table: table.to_string(),
        });
    }
    // A table the walk reads that this run did not read whole, on the
    // device or at the far end of a cable on a touched port: what was
    // not read cannot be said to depend on nothing.
    if let Some(table) = reads(&t.object)
        .iter()
        .find(|n| device.incomplete.contains(**n))
    {
        return Impact::Unknown(Unknown::NotCollected {
            table: table.to_string(),
        });
    }
    let mut w = Walk {
        run,
        out: Vec::new(),
        expected: Expected::default(),
    };
    let d = device.name.as_str();
    let ports: Vec<&str> = match &t.object {
        Object::Interface { name } | Object::Lag { name } => vec![name.as_str()],
        Object::InterfaceRange { names } => names.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    for p in ports {
        for (fd, _) in w.far_ends(d, p) {
            if let Some(table) = w
                .device(&fd)
                .and_then(|far| FAR_END_READS.iter().find(|n| far.incomplete.contains(**n)))
            {
                return Impact::Unknown(Unknown::NotCollected {
                    table: table.to_string(),
                });
            }
        }
    }
    match &t.object {
        Object::Interface { name } => w.ports(&[(d.to_string(), name.clone())], t.change),
        Object::InterfaceRange { names } => w.ports(
            &names
                .iter()
                .map(|n| (d.to_string(), n.clone()))
                .collect::<Vec<_>>(),
            t.change,
        ),
        Object::Lag { name } => w.ports(&[(d.to_string(), name.clone())], t.change),
        Object::Vlan { vlan } => w.vlan(d, None, *vlan),
        Object::TrunkVlan { interface, vlan } => w.vlan(d, Some(interface), *vlan),
        Object::Route { vrf, prefix, mask } => w.route(d, vrf, prefix, &mask.to_string()),
        Object::RoutingProcess { proto, .. } => w.process(d, proto, t.change),
        Object::Acl { name } => w.acl(d, name),
        Object::Policy { name } => w.policy(d, name),
        Object::NatRule { seq } => w.own(d, "nat_rule", |r| r.get("seq") == Some(seq.as_str())),
        Object::FhrpGroup { interface, group } => w.fhrp(d, Some(interface), Some(group)),
        Object::Vrf { name } => w.vrf(d, name),
        // Nothing in a run depends on a device's own SSH server or keys.
        Object::ManagementPlane => {}
    }
    let mut dependents = w.out;
    dependents.sort();
    // One port is one dependent, however many spellings of it (`Po1`,
    // `Port-channel1`) the way to it went through.
    let mut once: Vec<Dependent> = Vec::new();
    for d in dependents {
        let said = |o: &Dependent| {
            (&o.device, o.kind, o.because, &o.cite) == (&d.device, d.kind, d.because, &d.cite)
                && same_port(&o.subject, &d.subject)
        };
        if !once.iter().any(said) {
            once.push(d);
        }
    }
    let dependents = once;
    let me = name_key(d);
    let reached: BTreeSet<String> = dependents
        .iter()
        .filter(|x| name_key(&x.device) != me)
        .map(|x| x.device.clone())
        .collect();
    Impact::Known {
        dependents,
        expected: w.expected,
        reached: reached.into_iter().collect(),
    }
}

struct Walk<'a> {
    run: &'a Run,
    out: Vec<Dependent>,
    expected: Expected,
}

impl<'a> Walk<'a> {
    fn device(&self, name: &str) -> Option<&'a DeviceRows> {
        self.run.device(name)
    }

    fn all(&self) -> &'a [DeviceRows] {
        &self.run.devices
    }

    fn depend(
        &mut self,
        row: &CitedRow,
        device: &str,
        kind: Kind,
        subject: String,
        because: Because,
    ) {
        self.out.push(Dependent {
            device: device.to_string(),
            kind,
            subject,
            because,
            cite: row.cite.clone(),
        });
    }

    fn expect_row(&mut self, device: &str, table: &str, row: &Row) {
        self.expected.fact(device, table, fact_key(table, row));
    }

    /// Every row of every table that is about the port.
    fn rows_on(&self, device: &str, port: &str) -> Vec<(&'static str, &'a CitedRow)> {
        let Some(d) = self.device(device) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (table, column) in PORT_COLUMN {
            for r in d.rows(table) {
                if r.row.get(column).is_some_and(|v| same_port(v, port)) {
                    out.push((*table, r));
                }
            }
        }
        out
    }

    /// The bundle's member ports, when `port` is a bundle.
    fn members(&self, device: &str, port: &str) -> Vec<String> {
        let Some(d) = self.device(device) else {
            return Vec::new();
        };
        d.rows("lag")
            .iter()
            .filter(|r| r.row.get("name").is_some_and(|n| same_port(n, port)))
            .flat_map(|r| r.row.list("members"))
            .collect()
    }

    /// The bundles the port is a member of.
    fn bundles_of(&self, device: &str, port: &str) -> Vec<&'a CitedRow> {
        let Some(d) = self.device(device) else {
            return Vec::new();
        };
        d.rows("lag")
            .iter()
            .filter(|r| r.row.list("members").iter().any(|m| same_port(m, port)))
            .collect()
    }

    /// The far end of every cable on the port (or, for a bundle, on its
    /// members), from the run's links and from the port's own CDP and LLDP
    /// rows.
    fn far_ends(&self, device: &str, port: &str) -> Vec<(String, String)> {
        let mut ports = vec![port.to_string()];
        ports.extend(self.members(device, port));
        let me = name_key(device);
        let mut out: Vec<(String, String)> = Vec::new();
        let add = |out: &mut Vec<(String, String)>, dev: &str, p: &str| {
            let Some(d) = self.device(dev) else { return };
            if !out.iter().any(|(od, op)| od == &d.name && same_port(op, p)) {
                out.push((d.name.clone(), p.to_string()));
            }
        };
        for p in &ports {
            for c in &self.run.links {
                let ends = [
                    (&c.a_dev, &c.a_if, &c.b_dev, &c.b_if),
                    (&c.b_dev, &c.b_if, &c.a_dev, &c.a_if),
                ];
                for (here, here_if, there, there_if) in ends {
                    if name_key(here) == me && here_if.as_deref().is_some_and(|i| same_port(i, p)) {
                        if let Some(q) = there_if {
                            add(&mut out, there, q);
                        }
                    }
                }
            }
            if let Some(d) = self.device(device) {
                for r in d
                    .rows("neighbor")
                    .iter()
                    .filter(|r| r.row.get("local_if").is_some_and(|l| same_port(l, p)))
                {
                    if let (Some(sys), Some(q)) =
                        (r.row.get("rem_sysname"), r.row.get("rem_port_id"))
                    {
                        add(&mut out, sys, q);
                    }
                }
            }
        }
        out
    }

    /// The device and interface an address is configured on.
    fn owner_of(&self, ip: &str) -> Option<(String, String)> {
        let ip = ip.split('/').next().unwrap_or(ip).trim();
        self.run.devices.iter().find_map(|d| {
            d.rows("ip_address")
                .iter()
                .find(|r| {
                    r.row
                        .get("ip")
                        .is_some_and(|v| v.split('/').next() == Some(ip))
                })
                .and_then(|r| {
                    r.row
                        .get("interface")
                        .map(|i| (d.name.clone(), i.to_string()))
                })
        })
    }

    /// The prefixes connected on the port, as (VRF, prefix, mask).
    fn connected(&self, device: &str, port: &str) -> Vec<(String, String, String)> {
        let Some(d) = self.device(device) else {
            return Vec::new();
        };
        d.rows("route")
            .iter()
            .filter(|r| {
                is_subnet(&r.row) && r.row.get("interface").is_some_and(|i| same_port(i, port))
            })
            .filter_map(|r| {
                Some((
                    r.row.get("vrf").unwrap_or("").to_string(),
                    r.row.get("prefix")?.to_string(),
                    r.row.get("mask")?.to_string(),
                ))
            })
            .collect()
    }

    /// Every device running the protocol in the same area or AS as the
    /// port, by the protocol's own interface rows; the port's device alone
    /// when none say.
    fn area_of(&self, device: &str, port: Option<&str>, proto: Option<&str>) -> BTreeSet<String> {
        let mut out: BTreeSet<String> = [self
            .device(device)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| device.to_string())]
        .into();
        let Some(d) = self.device(device) else {
            return out;
        };
        let mine: BTreeSet<(String, String)> = d
            .rows("routing_neighbor")
            .iter()
            .filter(|r| port.is_none_or(|p| r.row.get("local_if").is_some_and(|l| same_port(l, p))))
            .filter(|r| {
                proto.is_none_or(|p| {
                    r.row
                        .get("proto")
                        .is_some_and(|x| x.eq_ignore_ascii_case(p))
                })
            })
            .filter_map(|r| {
                Some((
                    r.row.get("proto")?.to_ascii_lowercase(),
                    r.row.get("area_or_as")?.to_string(),
                ))
            })
            .collect();
        for other in self.all() {
            if other.rows("routing_neighbor").iter().any(|r| {
                r.row
                    .get("proto")
                    .zip(r.row.get("area_or_as"))
                    .is_some_and(|(p, a)| mine.contains(&(p.to_ascii_lowercase(), a.to_string())))
            }) {
                out.insert(other.name.clone());
            }
        }
        out
    }

    /// Every device whose spanning tree, VLAN list or trunks have the VLAN.
    fn vlan_devices(&self, vlan: u16) -> BTreeSet<String> {
        self.run
            .devices
            .iter()
            .filter(|d| {
                d.rows("stp")
                    .iter()
                    .any(|r| r.row.get("instance").and_then(vlan_of) == Some(vlan))
                    || d.rows("vlan")
                        .iter()
                        .any(|r| r.row.get("vlan_id").and_then(vlan_of) == Some(vlan))
                    || d.rows("trunk").iter().any(|r| {
                        r.row
                            .get("allowed_vlans")
                            .and_then(vlan_list)
                            .is_some_and(|l| l.contains(&vlan))
                    })
            })
            .map(|d| d.name.clone())
            .collect()
    }

    /// The VLAN's spanning tree, MAC table and trunk lists, which move together.
    fn vlan_classes(&mut self, vlans: &BTreeSet<u16>) {
        for v in vlans {
            let devices = self.vlan_devices(*v);
            self.expected.class(Class::SpanningTree {
                vlan: *v,
                devices: devices.clone(),
            });
            self.expected.class(Class::MacRelearn {
                vlan: *v,
                devices: devices.clone(),
            });
            self.expected.class(Class::TrunkVlans {
                vlans: [*v].into(),
                devices,
            });
        }
    }

    /// Ports changed or taken down: when down, the far end of each cable
    /// goes down with it.
    fn ports(&mut self, ports: &[(String, String)], change: Change) {
        let down = change != Change::Changed;
        let mut all: Vec<(String, String)> = ports.to_vec();
        let mut far: Vec<(String, String)> = Vec::new();
        for (d, p) in ports {
            // A bundle is negotiated across its cables: a change to it or to
            // one of its members moves the bundle at the far end as well.
            let bundled = !self.members(d, p).is_empty() || !self.bundles_of(d, p).is_empty();
            for (fd, fp) in self.far_ends(d, p) {
                if let Some(cited) = self
                    .neighbor_row(&fd, &fp, d)
                    .or_else(|| self.neighbor_row(d, p, &fd))
                {
                    if down {
                        self.depend(cited, &fd, Kind::Neighbor, fp.clone(), Because::CableOnPort);
                    }
                }
                if down || bundled {
                    all.push((fd.clone(), fp.clone()));
                }
                far.push((fd, fp));
            }
        }
        let on: BTreeSet<(String, String)> = all
            .iter()
            .map(|(d, p)| (name_key(d), port_key(p)))
            .collect();
        let is_on = |d: &str, p: &str| on.contains(&(name_key(d), port_key(p)));
        // Adjacencies over the cable, at both ends whether or not it goes down.
        let mut adjacency_ports = all.clone();
        adjacency_ports.extend(far.iter().cloned());
        for (d, p) in &all {
            self.expected.class(Class::Port {
                device: d.clone(),
                port: p.clone(),
            });
        }
        for (d, p) in &adjacency_ports {
            for (table, r) in self.rows_on(d, p) {
                if table == "routing_neighbor" && is_adjacency(&r.row) {
                    let subject = format!(
                        "{} {}",
                        r.row.get("proto").unwrap_or(""),
                        r.row.get("neighbor_id").unwrap_or("")
                    )
                    .trim()
                    .to_string();
                    self.depend(r, d, Kind::Adjacency, subject, Because::AdjacencyOnPort);
                    self.expect_row(d, table, &r.row);
                }
            }
        }
        // An adjacency elsewhere to an address on a touched port.
        let addresses: Vec<(String, String)> = all
            .iter()
            .flat_map(|(d, p)| {
                self.rows_on(d, p)
                    .into_iter()
                    .filter(|(t, _)| *t == "ip_address")
                    .filter_map(|(_, r)| {
                        r.row
                            .get("ip")
                            .map(|ip| (d.clone(), ip.split('/').next().unwrap_or(ip).to_string()))
                    })
            })
            .collect();
        for other in self.all() {
            for r in other
                .rows("routing_neighbor")
                .iter()
                .filter(|r| is_adjacency(&r.row))
            {
                if r.row.get("neighbor_ip").is_some_and(|ip| {
                    addresses
                        .iter()
                        .any(|(d, a)| a == ip && name_key(d) != name_key(&other.name))
                }) {
                    let subject = format!(
                        "{} {}",
                        r.row.get("proto").unwrap_or(""),
                        r.row.get("neighbor_id").unwrap_or("")
                    )
                    .trim()
                    .to_string();
                    self.depend(
                        r,
                        &other.name,
                        Kind::Adjacency,
                        subject,
                        Because::AdjacencyOnPort,
                    );
                    self.expect_row(&other.name, "routing_neighbor", &r.row);
                }
            }
        }
        let mut vlans: BTreeSet<u16> = BTreeSet::new();
        let mut routed = false;
        for (d, p) in &all {
            for (table, r) in self.rows_on(d, p) {
                if table == "route" && !is_connected(&r.row) {
                    routed = true;
                    let other_path = self.other_path(d, &r.row, &|i| is_on(d, i));
                    // A route with another path keeps its prefix: only its
                    // next hops narrow, which the reconvergence covers. Its
                    // going altogether is not expected.
                    if !other_path {
                        self.expect_row(d, table, &r.row);
                    }
                    let subject = prefix_of(&r.row);
                    self.depend(
                        r,
                        d,
                        Kind::Route,
                        subject,
                        if other_path {
                            Because::EcmpNarrows
                        } else {
                            Because::NextHopOnPort
                        },
                    );
                    continue;
                }
                // Every other fact about the port may move.
                self.expect_row(d, table, &r.row);
                match table {
                    "route" => routed = true,
                    "stp" => vlans.extend(r.row.get("instance").and_then(vlan_of)),
                    "routing_neighbor" => routed = true,
                    _ => {}
                }
            }
            for b in self.bundles_of(d, p) {
                let name = b.row.get("name").unwrap_or("").to_string();
                self.depend(b, d, Kind::Bundle, name.clone(), Because::BundleMember);
                self.expect_row(d, "lag", &b.row);
                // The bundle's speed and members change, and with them its
                // spanning-tree cost on every VLAN it carries.
                for (table, r) in self.rows_on(d, &name) {
                    if table == "route"
                        && !is_connected(&r.row)
                        && self.other_path(d, &r.row, &|i| same_port(i, &name) || is_on(d, i))
                    {
                        routed = true;
                        continue;
                    }
                    self.expect_row(d, table, &r.row);
                    if table == "stp" {
                        vlans.extend(r.row.get("instance").and_then(vlan_of));
                    }
                }
            }
            for m in self.members(d, p) {
                for (table, r) in self.rows_on(d, &m) {
                    if table == "route"
                        && !is_connected(&r.row)
                        && self.other_path(d, &r.row, &|i| same_port(i, &m) || is_on(d, i))
                    {
                        routed = true;
                        continue;
                    }
                    self.expect_row(d, table, &r.row);
                }
            }
            if self.rows_on(d, p).iter().any(|(t, _)| *t == "fhrp") {
                self.fhrp(d, Some(p), None);
            }
        }
        if down {
            // The prefixes connected on a port that goes down leave every
            // routing table that learned them.
            let mut connected: BTreeSet<(String, String, String)> = BTreeSet::new();
            for (d, p) in &all {
                connected.extend(self.connected(d, p));
            }
            for (vrf, prefix, mask) in connected {
                let mut devices = BTreeSet::new();
                for other in self.all() {
                    for r in other.rows("route") {
                        if !is_connected(&r.row)
                            && r.row.get("vrf").unwrap_or("") == vrf
                            && r.row.get("prefix") == Some(prefix.as_str())
                            && r.row.get("mask") == Some(mask.as_str())
                        {
                            self.out.push(Dependent {
                                device: other.name.clone(),
                                kind: Kind::Route,
                                subject: prefix_of(&r.row),
                                because: Because::ConnectedPrefixWithdrawn,
                                cite: r.cite.clone(),
                            });
                            devices.insert(other.name.clone());
                        }
                    }
                }
                if !devices.is_empty() {
                    self.expected.class(Class::PrefixWithdrawn {
                        vrf,
                        prefix,
                        mask,
                        devices,
                    });
                }
            }
        }
        if routed {
            for (d, p) in ports {
                let vrf = self
                    .connected(d, p)
                    .into_iter()
                    .next()
                    .map(|c| c.0)
                    .unwrap_or_default();
                let devices = self.area_of(d, Some(p), None);
                self.expected
                    .class(Class::RoutesReconverge { vrf, devices });
            }
        }
        self.vlan_classes(&vlans);
    }

    /// Whether the route has a path, on the device's other rows for the
    /// same prefix, through an interface `on` does not hold.
    fn other_path(&self, device: &str, route: &Row, on: &dyn Fn(&str) -> bool) -> bool {
        let Some(dev) = self.device(device) else {
            return false;
        };
        let key = fact_key("route", route);
        dev.rows("route").iter().any(|o| {
            fact_key("route", &o.row) == key && o.row.get("interface").is_some_and(|i| !on(i))
        })
    }

    /// The CDP or LLDP row on `device`'s `port` that names `other`.
    fn neighbor_row(&self, device: &str, port: &str, other: &str) -> Option<&'a CitedRow> {
        let d = self.device(device)?;
        d.rows("neighbor").iter().find(|r| {
            r.row.get("local_if").is_some_and(|l| same_port(l, port))
                && r.row
                    .get("rem_sysname")
                    .is_some_and(|s| name_key(s) == name_key(other))
        })
    }

    /// A VLAN taken off the device, or off one trunk.
    fn vlan(&mut self, device: &str, trunk: Option<&String>, vlan: u16) {
        let Some(d) = self.device(device) else { return };
        let on_trunk = |r: &Row, column: &str| {
            trunk.is_none_or(|t| r.get(column).is_some_and(|i| same_port(i, t)))
        };
        for r in d
            .rows("vlan")
            .iter()
            .filter(|r| trunk.is_none() && r.row.get("vlan_id").and_then(vlan_of) == Some(vlan))
        {
            self.expect_row(&d.name, "vlan", &r.row);
        }
        for r in d.rows("stp").iter().filter(|r| {
            r.row.get("instance").and_then(vlan_of) == Some(vlan)
                && (trunk.is_none() || on_trunk(&r.row, "interface"))
        }) {
            self.expect_row(&d.name, "stp", &r.row);
        }
        for r in d.rows("mac_table").iter().filter(|r| {
            r.row.get("vlan").and_then(vlan_of) == Some(vlan) && on_trunk(&r.row, "interface")
        }) {
            self.expect_row(&d.name, "mac_table", &r.row);
        }
        let trunks: Vec<&CitedRow> = d
            .rows("trunk")
            .iter()
            .filter(|r| {
                on_trunk(&r.row, "interface")
                    && r.row
                        .get("allowed_vlans")
                        .and_then(vlan_list)
                        .is_some_and(|l| l.contains(&vlan))
            })
            .collect();
        for r in trunks {
            self.expect_row(&d.name, "trunk", &r.row);
            let Some(port) = r.row.get("interface") else {
                continue;
            };
            for (fd, fp) in self.far_ends(&d.name, port) {
                let Some(far) = self.device(&fd) else {
                    continue;
                };
                // A cable on a bundle's member: the trunk is the bundle.
                let mut names = vec![fp.clone()];
                names.extend(
                    self.bundles_of(&fd, &fp)
                        .into_iter()
                        .filter_map(|b| b.row.get("name").map(str::to_string)),
                );
                for name in names {
                    if let Some(cited) = far
                        .rows("trunk")
                        .iter()
                        .find(|t| t.row.get("interface").is_some_and(|i| same_port(i, &name)))
                    {
                        self.depend(
                            cited,
                            &fd,
                            Kind::TrunkPeer,
                            name.clone(),
                            Because::TrunkCarriesVlan,
                        );
                    }
                }
            }
        }
        if trunk.is_none() {
            // The VLAN's interface goes down with it.
            let svi = format!("Vlan{vlan}");
            if !self.rows_on(&d.name, &svi).is_empty() {
                self.ports(&[(d.name.clone(), svi)], Change::Down);
            }
        }
        self.vlan_classes(&[vlan].into());
    }

    /// A route added, changed or removed: the same prefix wherever else it
    /// was learned may follow.
    fn route(&mut self, device: &str, vrf: &str, prefix: &str, mask: &str) {
        let mut probe = Row::default();
        for (c, v) in [("vrf", vrf), ("prefix", prefix), ("mask", mask)] {
            if !v.is_empty() {
                probe.columns.insert(c.into(), v.into());
            }
        }
        self.expected
            .fact(device, "route", fact_key("route", &probe));
        let mut devices = BTreeSet::new();
        for other in self.all() {
            if name_key(&other.name) == name_key(device) {
                continue;
            }
            for r in other.rows("route") {
                if !is_connected(&r.row)
                    && r.row.get("vrf").unwrap_or("") == vrf
                    && r.row.get("prefix") == Some(prefix)
                    && r.row.get("mask") == Some(mask)
                {
                    self.out.push(Dependent {
                        device: other.name.clone(),
                        kind: Kind::Route,
                        subject: prefix_of(&r.row),
                        because: Because::PrefixLearned,
                        cite: r.cite.clone(),
                    });
                    devices.insert(other.name.clone());
                }
            }
        }
        if !devices.is_empty() {
            self.expected.class(Class::PrefixWithdrawn {
                vrf: vrf.into(),
                prefix: prefix.into(),
                mask: mask.into(),
                devices,
            });
        }
    }

    /// A routing process: its adjacencies at both ends, and the area or AS
    /// around it reconverges.
    fn process(&mut self, device: &str, proto: &str, change: Change) {
        let Some(d) = self.device(device) else { return };
        let ports: Vec<String> = d
            .rows("routing_neighbor")
            .iter()
            .filter(|r| {
                is_adjacency(&r.row)
                    && r.row
                        .get("proto")
                        .is_some_and(|p| p.eq_ignore_ascii_case(proto))
            })
            .filter_map(|r| r.row.get("local_if").map(str::to_string))
            .collect();
        for r in d.rows("routing_neighbor").iter().filter(|r| {
            r.row
                .get("proto")
                .is_some_and(|p| p.eq_ignore_ascii_case(proto))
        }) {
            self.expect_row(&d.name, "routing_neighbor", &r.row);
            if is_adjacency(&r.row) {
                let subject = format!(
                    "{} {}",
                    r.row.get("proto").unwrap_or(""),
                    r.row.get("neighbor_id").unwrap_or("")
                )
                .trim()
                .to_string();
                self.depend(
                    r,
                    &d.name,
                    Kind::Adjacency,
                    subject,
                    Because::AdjacencyOfObject,
                );
                // The other end, on whichever device holds the neighbour's address.
                if let Some((od, oif)) = r.row.get("neighbor_ip").and_then(|ip| self.owner_of(ip)) {
                    for (_, o) in self
                        .rows_on(&od, &oif)
                        .into_iter()
                        .filter(|(t, o)| *t == "routing_neighbor" && is_adjacency(&o.row))
                    {
                        let subject = format!(
                            "{} {}",
                            o.row.get("proto").unwrap_or(""),
                            o.row.get("neighbor_id").unwrap_or("")
                        )
                        .trim()
                        .to_string();
                        self.depend(o, &od, Kind::Adjacency, subject, Because::AdjacencyOfObject);
                        self.expect_row(&od, "routing_neighbor", &o.row);
                    }
                }
            }
        }
        if change != Change::Changed {
            let code = route_code(proto);
            for r in d.rows("route").iter().filter(|r| {
                code.is_some_and(|c| r.row.get("proto").is_some_and(|p| p.starts_with(c)))
            }) {
                self.expect_row(&d.name, "route", &r.row);
            }
            self.originated(d, proto, code);
        }
        let mut devices = self.area_of(&d.name, None, Some(proto));
        for p in ports {
            devices.extend(self.area_of(&d.name, Some(&p), Some(proto)));
        }
        self.expected.class(Class::RoutesReconverge {
            vrf: String::new(),
            devices,
        });
    }

    /// The prefixes connected on the device's interfaces in the process
    /// that no other device has connected: with the process gone, every
    /// router that learned one through it loses it.
    fn originated(&mut self, d: &'a DeviceRows, proto: &str, code: Option<&str>) {
        let ports: Vec<String> = d
            .rows("routing_neighbor")
            .iter()
            .filter(|r| {
                !is_adjacency(&r.row)
                    && r.row
                        .get("proto")
                        .is_some_and(|p| p.eq_ignore_ascii_case(proto))
            })
            .filter_map(|r| r.row.get("local_if").map(str::to_string))
            .collect();
        let mut prefixes: BTreeSet<(String, String, String)> = BTreeSet::new();
        for p in &ports {
            prefixes.extend(self.connected(&d.name, p));
        }
        let me = name_key(&d.name);
        let same = |r: &Row, (vrf, prefix, mask): &(String, String, String)| {
            r.get("vrf").unwrap_or("") == vrf
                && r.get("prefix") == Some(prefix.as_str())
                && r.get("mask") == Some(mask.as_str())
        };
        for k in prefixes {
            let elsewhere = self.all().iter().any(|o| {
                name_key(&o.name) != me
                    && o.rows("route")
                        .iter()
                        .any(|r| is_subnet(&r.row) && same(&r.row, &k))
            });
            if elsewhere {
                continue;
            }
            let mut devices = BTreeSet::new();
            for other in self.all().iter().filter(|o| name_key(&o.name) != me) {
                for r in other.rows("route").iter().filter(|r| same(&r.row, &k)) {
                    let learned = match code {
                        Some(c) => r.row.get("proto").is_some_and(|p| p.starts_with(c)),
                        None => !is_connected(&r.row),
                    };
                    if learned {
                        self.out.push(Dependent {
                            device: other.name.clone(),
                            kind: Kind::Route,
                            subject: prefix_of(&r.row),
                            because: Because::ProcessPrefixWithdrawn,
                            cite: r.cite.clone(),
                        });
                        devices.insert(other.name.clone());
                    }
                }
            }
            if !devices.is_empty() {
                let (vrf, prefix, mask) = k;
                self.expected.class(Class::PrefixWithdrawn {
                    vrf,
                    prefix,
                    mask,
                    devices,
                });
            }
        }
    }

    /// An access list: its entries, and every interface it is applied to.
    fn acl(&mut self, device: &str, name: &str) {
        self.own(device, "acl", |r| r.get("name") == Some(name));
        self.bindings(device, name);
    }

    /// Every interface a binding applies list or policy `name` to.
    fn bindings(&mut self, device: &str, name: &str) {
        let Some(d) = self.device(device) else { return };
        for r in d
            .rows("fw_binding")
            .iter()
            .filter(|r| r.row.get("policy") == Some(name))
        {
            let subject = [r.row.get("interface"), r.row.get("direction")]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            self.depend(r, &d.name, Kind::Binding, subject, Because::AppliedTo);
            self.expect_row(&d.name, "fw_binding", &r.row);
        }
    }

    /// A firewall policy: its rules, and where a binding names it (ASA's
    /// `access-group` binds an access list, its policy, to an interface),
    /// every interface it is applied to.
    fn policy(&mut self, device: &str, name: &str) {
        self.own(device, "fw_policy", |r| r.get("name") == Some(name));
        self.bindings(device, name);
    }

    /// An object whose own rows are all that is known to move.
    fn own(&mut self, device: &str, table: &str, is: impl Fn(&Row) -> bool) {
        let Some(d) = self.device(device) else { return };
        for r in d.rows(table).iter().filter(|r| is(&r.row)) {
            self.expect_row(&d.name, table, &r.row);
        }
    }

    /// An FHRP group (or every group on an interface): the other members,
    /// by the same virtual address or by the peer the device names.
    fn fhrp(&mut self, device: &str, interface: Option<&String>, group: Option<&String>) {
        let Some(d) = self.device(device) else { return };
        let mine: Vec<&CitedRow> = d
            .rows("fhrp")
            .iter()
            .filter(|r| {
                interface.is_none_or(|i| r.row.get("interface").is_some_and(|x| same_port(x, i)))
                    && group.is_none_or(|g| r.row.get("group") == Some(g.as_str()))
            })
            .collect();
        for r in mine {
            self.expect_row(&d.name, "fhrp", &r.row);
            let vip = r.row.get("vip");
            let grp = r.row.get("group");
            let mut peers: BTreeSet<String> = BTreeSet::new();
            for ip in peer_addresses(&r.row) {
                if let Some((owner, _)) = self.owner_of(&ip) {
                    peers.insert(owner);
                }
            }
            for other in self.all() {
                if other
                    .rows("fhrp")
                    .iter()
                    .any(|o| o.row.get("group") == grp && vip.is_some() && o.row.get("vip") == vip)
                {
                    peers.insert(other.name.clone());
                }
            }
            peers.retain(|p| name_key(p) != name_key(&d.name));
            for peer in peers {
                let Some(pd) = self.device(&peer) else {
                    continue;
                };
                let theirs = pd.rows("fhrp").iter().find(|o| {
                    o.row.get("group") == grp && (vip.is_none() || o.row.get("vip") == vip)
                });
                match theirs {
                    Some(o) => {
                        self.depend(
                            o,
                            &pd.name,
                            Kind::FhrpPeer,
                            grp.unwrap_or("").to_string(),
                            Because::FhrpGroup,
                        );
                        self.expect_row(&pd.name, "fhrp", &o.row);
                    }
                    None => self.depend(
                        r,
                        &pd.name,
                        Kind::FhrpPeer,
                        grp.unwrap_or("").to_string(),
                        Because::FhrpGroup,
                    ),
                }
            }
        }
    }

    /// A VRF: its interfaces and adjacencies, and every route in it on the device.
    fn vrf(&mut self, device: &str, name: &str) {
        let Some(d) = self.device(device) else { return };
        for r in d
            .rows("vrf")
            .iter()
            .filter(|r| r.row.get("name") == Some(name))
        {
            self.expect_row(&d.name, "vrf", &r.row);
            for i in r.row.list("interfaces") {
                self.depend(r, &d.name, Kind::VrfMember, i, Because::InVrf);
            }
        }
        for table in ["route", "ip_address", "arp"] {
            for r in d
                .rows(table)
                .iter()
                .filter(|r| r.row.get("vrf") == Some(name))
            {
                self.expect_row(&d.name, table, &r.row);
            }
        }
        for r in d
            .rows("routing_neighbor")
            .iter()
            .filter(|r| is_adjacency(&r.row) && r.row.get("vrf") == Some(name))
        {
            let subject = format!(
                "{} {}",
                r.row.get("proto").unwrap_or(""),
                r.row.get("neighbor_id").unwrap_or("")
            )
            .trim()
            .to_string();
            self.depend(
                r,
                &d.name,
                Kind::Adjacency,
                subject,
                Because::AdjacencyOfObject,
            );
            self.expect_row(&d.name, "routing_neighbor", &r.row);
        }
    }
}

/// The addresses an FHRP row names for the group's other members: the
/// table's `peer_ip`, or, where IOS's `show standby brief` leaves its
/// Active and Standby columns beside the row, whichever is not `local`.
pub(crate) fn peer_addresses(r: &Row) -> Vec<String> {
    let mut out: Vec<String> = r
        .get("peer_ip")
        .map(|p| vec![p.to_string()])
        .unwrap_or_default();
    for k in ["active", "standby"] {
        if let Some(v) = r.extra.get(k).and_then(|v| v.as_str()) {
            if v.parse::<std::net::IpAddr>().is_ok() && !out.iter().any(|o| o == v) {
                out.push(v.to_string());
            }
        }
    }
    out
}

/// A route as `prefix/mask`, with its VRF when it has one.
fn prefix_of(r: &Row) -> String {
    let base = format!(
        "{}/{}",
        r.get("prefix").unwrap_or(""),
        r.get("mask").unwrap_or("")
    );
    match r.get("vrf") {
        Some(v) => format!("{base} (VRF {v})"),
        None => base,
    }
}

/// The routing table's code for a protocol's routes.
fn route_code(proto: &str) -> Option<&'static str> {
    match proto.to_ascii_lowercase().as_str() {
        "ospf" => Some("O"),
        "eigrp" => Some("D"),
        "bgp" => Some("B"),
        "rip" => Some("R"),
        "isis" => Some("i"),
        _ => None,
    }
}
