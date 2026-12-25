//! A device or link failure swept over a collection run: which prefixes
//! lose their way, and what happens to the flows that were named.
//!
//! Two parts, both within the limits in [`LIMITS`], which every result
//! carries:
//!
//! - **Per device and prefix.** Each device that is not itself marked down
//!   keeps the routes it held when it was collected. A route whose every
//!   next hop leaves by a port that is down (marked, or at the far end of
//!   its cable, or facing a device marked down) or goes to a device marked
//!   down has no next hop left: the prefix loses its way on that device.
//!   And on a VLAN's subnet, an address the device reached at layer 2
//!   before, and reaches no longer because every way to it crosses what
//!   is down, loses its way too: that is how a failure shows where no
//!   routing table was collected, or where the subnet is attached. Each is
//!   cited by the reply the route, the ARP entry or the address was read
//!   from, and an address behind a cut by every hop of the way it took.
//! - **Named flows only.** The flows of interest are re-traced with what
//!   is down by [`crate::paths::retrace`], every hop cited, and each is
//!   judged: no path in the collected routes, rerouted, its equal-cost
//!   paths narrowed, its verdict or its NAT changed, unchanged, or not
//!   judged and why.
//!
//! Pure and deterministic: the same run and the same failure give the same
//! result. Nothing here contacts a device or changes a configuration.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use corelens_path::model::{link_local, mask, Box_, NextHop, Prefix, RouteEntry};
use corelens_path::walk::{svi_vlan, Ending};
use corelens_path::Net;
use corelens_topology::identity::name_key;
use corelens_topology::ifname::key as port_key;
use serde::Serialize;

use crate::model::{Cite, Run};
use crate::paths::{retrace, CitedPath, Down, Flow, FlowImpact, Verdict};

/// What a sweep does not do, said with every result.
pub const LIMITS: [&str; 4] = [
    "Routes are not withdrawn: each device keeps the routes it held when the run collected it, less the next hops through what is down.",
    "Routing protocols and spanning tree are not recomputed: where the collected tables leave no way, a routing protocol may still find one.",
    "Only collected routes are known: a route, a device or a link the run did not collect is not part of the answer.",
    "Flows are those named: the flows of interest, and no others, are re-traced.",
];

/// How deep a next hop with no interface is looked up again in the same
/// table, as the path walk does.
const MAX_RECURSION: usize = 3;

/// Why a prefix loses its way on a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Loss {
    /// A route whose every next hop is through what is down.
    NoNextHop,
    /// A subnet attached on a port that is down.
    ConnectedDown,
    /// An address on a VLAN's subnet, reached at layer 2 before and
    /// now only across what is down.
    BehindCut,
}

/// One prefix a device would hold with no way left.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LostPrefix {
    /// The device that would hold it, as the run names it.
    pub device: String,
    pub vrf: String,
    /// `10.10.0.0/24`; an address behind a cut is its host prefix.
    pub prefix: String,
    /// The VLAN an address behind a cut is in.
    pub vlan: Option<String>,
    pub loss: Loss,
    /// The route's protocol, as one word, where a route is lost.
    pub protocol: Option<String>,
    /// How many next hops it had before (a route), or 0.
    pub next_hops: usize,
    /// The replies it was read from: the route; for an address behind a
    /// cut, the ARP entry or the address and every hop of the way it took.
    pub cites: Vec<Cite>,
    #[serde(skip)]
    order: (Prefix, Loss),
}

/// What a failure does to one named flow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FlowVerdict {
    /// It was delivered, and the collected routes and links leave it no
    /// way: a routing protocol may still find one.
    NoPathInCollectedRoutes,
    /// Still delivered, by another way.
    Rerouted,
    /// Still delivered, by fewer of the equal-cost ways it had.
    EcmpNarrowed,
    /// A firewall's verdict on it changes: allowed before and denied
    /// after, or the other way.
    VerdictChanged,
    /// Still delivered, with another address translation on the way.
    NatChanged,
    Unchanged,
    /// Not judged: it could not be traced over the run as collected, or
    /// after the failure it leaves the collected network, needs tables
    /// that were not collected, or loops.
    Unjudged {
        reason: String,
    },
}

/// One named flow, judged, with both traces cited hop by hop.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowSweep {
    pub result: FlowVerdict,
    #[serde(flatten)]
    pub impact: FlowImpact,
}

/// A failure swept over a run.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sweep {
    /// Always [`LIMITS`].
    pub limits: Vec<String>,
    pub down: Down,
    /// By device, VRF and prefix.
    pub prefixes: Vec<LostPrefix>,
    /// In the order they were named.
    pub flows: Vec<FlowSweep>,
}

/// Sweep `down` (devices and links, as the path what-if takes them) over
/// the run: the prefixes that lose their way on each device, and each of
/// `flows` re-traced and judged. Names are matched as the path walk
/// matches them; one the run does not hold changes nothing, so a caller
/// refuses unknown names before it sweeps.
pub fn sweep(net: &Net, run: &Run, down: &Down, flows: &[Flow]) -> Sweep {
    let down = Down {
        links: down.links.clone(),
        devices: down.devices.clone(),
        not_modelled: Vec::new(),
    };
    let marks = Marks::of(net, &down);
    let mut prefixes = Vec::new();
    for (i, b) in net.boxes.iter().enumerate() {
        if marks.devices.contains(&i) {
            continue;
        }
        prefixes.extend(routes_lost(&marks, run, i, b));
        prefixes.extend(behind_cut(net, run, &marks, i, b));
    }
    prefixes.sort_by(|a, b| {
        (name_key(&a.device), &a.vrf, a.order).cmp(&(name_key(&b.device), &b.vrf, b.order))
    });
    let flows = retrace(net, run, &down, flows)
        .into_iter()
        .map(|impact| FlowSweep {
            result: judge(&impact),
            impact,
        })
        .collect();
    Sweep {
        limits: LIMITS.iter().map(|l| l.to_string()).collect(),
        down,
        prefixes,
        flows,
    }
}

/// What is marked down, by box.
struct Marks<'a> {
    net: &'a Net,
    devices: BTreeSet<usize>,
    links: BTreeSet<(usize, String)>,
}

impl<'a> Marks<'a> {
    fn of(net: &'a Net, down: &Down) -> Marks<'a> {
        let devices = down
            .devices
            .iter()
            .filter_map(|d| net.find_box(d))
            .collect();
        // A port by every name it goes by: an ASA's routes name it by its `nameif`.
        let links = down
            .links
            .iter()
            .filter_map(|l| {
                net.find_box(&l.device).map(|b| {
                    net.boxes[b]
                        .port_keys(&l.interface)
                        .into_iter()
                        .map(move |k| (b, k))
                })
            })
            .flatten()
            .collect();
        Marks {
            net,
            devices,
            links,
        }
    }

    /// Whether a port carries nothing: marked down, marked at the far end
    /// of its cable, or facing a device marked down.
    fn port_down(&self, b: usize, port: &str) -> bool {
        if self.links.contains(&(b, port_key(port))) {
            return true;
        }
        match self.net.across(b, port) {
            Some((node, far)) => match self.net.by_node.get(&node) {
                Some(&f) => {
                    self.devices.contains(&f)
                        || far.is_some_and(|p| self.links.contains(&(f, port_key(&p))))
                }
                None => false,
            },
            None => false,
        }
    }

    /// Whether a next hop of box `b` is still a way out: its port is up,
    /// it is not a device marked down, and a next hop named only by its
    /// address still resolves, in the same table, to a way that is.
    fn alive(&self, b: usize, vrf: &str, nh: &NextHop, depth: usize) -> bool {
        let bx = &self.net.boxes[b];
        if let Some(i) = &nh.iface {
            if self.port_down(b, i) {
                return false;
            }
        }
        let Some(ip) = nh.ip else { return true };
        let table = nh.vrf.as_deref().unwrap_or(vrf);
        if self
            .net
            .box_at(table, ip)
            .is_some_and(|o| o != b && self.devices.contains(&o))
        {
            return false;
        }
        if nh.iface.is_some() {
            return true;
        }
        if let Some(i) = bx.addr_on_subnet(ip).and_then(|a| a.iface.as_deref()) {
            return !self.port_down(b, i);
        }
        if depth >= MAX_RECURSION {
            return true;
        }
        match longest(rib(bx), table, ip) {
            Some(r) => r
                .next_hops
                .iter()
                .any(|h| self.alive(b, table, h, depth + 1)),
            None => true,
        }
    }
}

/// The routes a device holds: its routing table, or its forwarding table
/// where only that was collected.
fn rib(b: &Box_) -> &[RouteEntry] {
    if b.routes.is_empty() {
        &b.fib
    } else {
        &b.routes
    }
}

fn longest<'r>(routes: &'r [RouteEntry], vrf: &str, ip: IpAddr) -> Option<&'r RouteEntry> {
    routes
        .iter()
        .filter(|r| r.vrf == vrf && !r.next_hops.is_empty() && r.net.contains(ip))
        .max_by_key(|r| r.net.len)
}

/// The reply a row read by `command` came from on `device`, preferring
/// `table`; a forwarding-table route is named `fib:<step>`.
fn cite_of(run: &Run, device: &str, command: &str, table: &str) -> Option<Cite> {
    let d = run.device(device)?;
    let step = command.strip_prefix("fib:").unwrap_or(command);
    d.rows(table)
        .iter()
        .chain(d.tables.values().flatten())
        .find(|r| r.row.command == step)
        .map(|r| r.cite.clone())
}

/// The first reply in `table` on `device` whose row says `ip`.
fn cite_ip(run: &Run, device: &str, table: &str, ip: IpAddr) -> Option<Cite> {
    let d = run.device(device)?;
    let says = |v: &str| {
        v.trim()
            .split(['/', '%', ' '])
            .next()
            .and_then(|a| a.trim().parse::<IpAddr>().ok())
            == Some(ip)
    };
    d.rows(table)
        .iter()
        .find(|r| r.row.columns.values().any(|v| says(v)))
        .or_else(|| d.rows(table).first())
        .map(|r| r.cite.clone())
}

/// The routes box `i` held with a next hop, and holds with none.
fn routes_lost(marks: &Marks<'_>, run: &Run, i: usize, b: &Box_) -> Vec<LostPrefix> {
    let mut out: BTreeMap<(String, Prefix), LostPrefix> = BTreeMap::new();
    for r in rib(b) {
        if corelens_path::model::proto_word(&r.proto) == "local" {
            continue;
        }
        // Next hops the device already reported down carried nothing before.
        let before: Vec<&NextHop> = r
            .next_hops
            .iter()
            .filter(|h| {
                h.iface
                    .as_deref()
                    .is_none_or(|p| !b.down_ifaces.contains(&port_key(p)))
            })
            .collect();
        if before.is_empty() || before.iter().any(|h| marks.alive(i, &r.vrf, h, 0)) {
            continue;
        }
        let loss = if r.is_connected() {
            Loss::ConnectedDown
        } else {
            Loss::NoNextHop
        };
        let cites = cite_of(run, &b.name, &r.command, "route")
            .into_iter()
            .collect();
        out.entry((r.vrf.clone(), r.net)).or_insert(LostPrefix {
            device: b.name.clone(),
            vrf: r.vrf.clone(),
            prefix: r.net.to_string(),
            vlan: None,
            loss,
            protocol: Some(corelens_path::model::proto_word(&r.proto)),
            next_hops: before.len(),
            cites,
            order: (r.net, loss),
        });
    }
    out.into_values().collect()
}

/// The addresses in box `i`'s VLANs that it reached at layer 2 before the
/// failure and reaches no longer: those of other collected devices on an
/// interface of the same VLAN (and subnet, where both lengths are known),
/// and the hosts in its ARP table on that VLAN, where a switch learned
/// their MAC on a port with no collected device behind it.
///
/// Reached means joined by cables whose ports may carry the VLAN: a port
/// with an address is routed and carries none, and a port the trunk or
/// VLAN tables say leaves the VLAN out carries none; where the tables do
/// not say, the cable is taken as carrying it. So an address is said to
/// lose its way only when no cable left could carry the VLAN to it.
fn behind_cut(net: &Net, run: &Run, marks: &Marks<'_>, i: usize, b: &Box_) -> Vec<LostPrefix> {
    // (VLAN, address) → its VRF, the replies that name it, and where it is:
    // a box, or a switch's port.
    type Where = Vec<(usize, Option<String>)>;
    let mut hosts: BTreeMap<(String, IpAddr), (String, Vec<Cite>, Where)> = BTreeMap::new();
    // A virtual address moves to another member of its group, as FHRP
    // would make it: it is not anyone's own.
    let vips: BTreeSet<IpAddr> = net
        .boxes
        .iter()
        .flat_map(|o| o.fhrp.iter().map(|f| f.vip))
        .collect();
    for a in &b.addrs {
        let Some(vlan) = a.iface.as_deref().and_then(svi_vlan) else {
            continue;
        };
        let subnet = a.subnet().filter(|s| !s.is_host());
        let mine = cite_ip(run, &b.name, "ip_address", a.ip);
        for (j, o) in net.boxes.iter().enumerate().filter(|(j, _)| *j != i) {
            for oa in o.addrs.iter().filter(|x| {
                !link_local(x.ip)
                    && x.iface.as_deref().and_then(svi_vlan).as_deref() == Some(vlan.as_str())
            }) {
                let theirs = oa.subnet().filter(|s| !s.is_host());
                if subnet.zip(theirs).is_some_and(|(s, t)| s != t)
                    || [subnet, theirs]
                        .into_iter()
                        .flatten()
                        .any(|s| edge_of(s, oa.ip))
                    || vips.contains(&oa.ip)
                {
                    continue;
                }
                let cites = mine
                    .iter()
                    .cloned()
                    .chain(cite_ip(run, &o.name, "ip_address", oa.ip))
                    .collect();
                hosts
                    .entry((vlan.clone(), oa.ip))
                    .or_insert_with(|| (a.vrf.clone(), cites, vec![(j, None)]));
            }
        }
        for e in b.arp.iter().filter(|e| {
            e.iface.as_deref().and_then(svi_vlan).as_deref() == Some(vlan.as_str())
                && !b.owns(e.ip)
                && !net.by_ip.contains_key(&e.ip)
                && !vips.contains(&e.ip)
        }) {
            let edges = edge_ports(net, &e.mac, &vlan);
            if edges.is_empty() {
                continue;
            }
            let cites = mine
                .iter()
                .cloned()
                .chain(cite_ip(run, &b.name, "arp", e.ip))
                .collect();
            hosts
                .entry((vlan.clone(), e.ip))
                .or_insert_with(|| (a.vrf.clone(), cites, edges));
        }
    }
    let mut out = Vec::new();
    let mut reach: BTreeMap<String, (Reach, Reach)> = BTreeMap::new();
    for ((vlan, ip), (vrf, mut cites, at)) in hosts {
        let (before, after) = reach.entry(vlan.clone()).or_insert_with(|| {
            (
                Reach::from(marks, i, &vlan, false),
                Reach::from(marks, i, &vlan, true),
            )
        });
        let reached = |r: &Reach, cut: bool| {
            at.iter().any(|(j, port)| {
                r.parent.contains_key(j)
                    && !(cut
                        && (marks.devices.contains(j)
                            || port.as_deref().is_some_and(|p| marks.port_down(*j, p))))
            })
        };
        if !reached(before, false) || reached(after, true) {
            continue;
        }
        // The way it was reached: each switch's own record of its neighbours.
        let to = at
            .iter()
            .map(|(j, _)| *j)
            .find(|j| before.parent.contains_key(j))
            .unwrap_or(i);
        for j in before.way(to) {
            let name = &net.boxes[j].name;
            let table = if run
                .device(name)
                .is_some_and(|d| !d.rows("neighbor").is_empty())
            {
                "neighbor"
            } else {
                "mac_table"
            };
            if let Some(c) = run
                .device(name)
                .and_then(|d| d.rows(table).first())
                .map(|r| r.cite.clone())
                .filter(|c| !cites.contains(c))
            {
                cites.push(c);
            }
        }
        let host = Prefix::new(ip, if ip.is_ipv6() { 128 } else { 32 });
        out.push(LostPrefix {
            device: b.name.clone(),
            vrf,
            prefix: host.to_string(),
            vlan: Some(vlan),
            loss: Loss::BehindCut,
            protocol: None,
            next_hops: 0,
            cites,
            order: (host, Loss::BehindCut),
        });
    }
    out
}

/// Whether `ip` is the subnet's own address or its broadcast address:
/// no one's address.
fn edge_of(s: Prefix, ip: IpAddr) -> bool {
    let all = if s.v6 {
        u128::MAX
    } else {
        u128::from(u32::MAX)
    };
    let host = Prefix::new(ip, if s.v6 { 128 } else { 32 }).addr;
    s.contains(ip) && (host == s.addr || host == s.addr | (!mask(s.len, s.v6) & all))
}

/// Where a switch learned `mac` in `vlan` on a port with no collected
/// device behind it: the host's own port.
fn edge_ports(net: &Net, mac: &str, vlan: &str) -> Vec<(usize, Option<String>)> {
    let mut out = Vec::new();
    for (j, bx) in net.boxes.iter().enumerate() {
        for e in bx.macs.iter().filter(|e| {
            e.mac == mac && e.vtep.is_none() && e.vlan.as_deref().is_none_or(|v| v == vlan)
        }) {
            let behind = net
                .across(j, &e.iface)
                .and_then(|(n, _)| net.by_node.get(&n).copied());
            if behind.is_none() && !out.contains(&(j, Some(e.iface.clone()))) {
                out.push((j, Some(e.iface.clone())));
            }
        }
    }
    out
}

/// The boxes joined to one at layer 2 in a VLAN, each with the box it was
/// reached from.
struct Reach {
    parent: BTreeMap<usize, usize>,
}

impl Reach {
    /// Breadth first over the cables whose ports may carry `vlan`; with
    /// `cut`, not over what is marked down.
    fn from(marks: &Marks<'_>, start: usize, vlan: &str, cut: bool) -> Reach {
        let net = marks.net;
        let mut parent = BTreeMap::from([(start, start)]);
        let mut queue = std::collections::VecDeque::from([start]);
        let carries = |b: usize, p: &str| {
            let bx = &net.boxes[b];
            bx.address_on(p).is_none()
                && bx.carries(p, vlan) != Some(false)
                && !bx.down_ifaces.contains(&port_key(p))
        };
        let open = |b: usize, p: &str| carries(b, p) && !(cut && marks.port_down(b, p));
        while let Some(u) = queue.pop_front() {
            if cut && marks.devices.contains(&u) {
                continue;
            }
            let me = &net.boxes[u].node_id;
            for c in &net.cables {
                let (mine, far, theirs) = if &c.a == me {
                    (&c.a_ports, &c.b, &c.b_ports)
                } else if &c.b == me {
                    (&c.b_ports, &c.a, &c.a_ports)
                } else {
                    continue;
                };
                let Some(&v) = net.by_node.get(far) else {
                    continue;
                };
                if parent.contains_key(&v) || (cut && marks.devices.contains(&v)) {
                    continue;
                }
                // A bundle is down with its own port; up, any member that
                // is up carries it.
                let pair = |k: usize| {
                    (
                        mine.get(k).map(|p| p.1.as_str()),
                        theirs
                            .get(k)
                            .or_else(|| theirs.first())
                            .map(|p| p.1.as_str()),
                    )
                };
                let up = |k: usize| match pair(k) {
                    (Some(x), Some(y)) => open(u, x) && open(v, y),
                    (Some(x), None) => open(u, x),
                    (None, Some(y)) => open(v, y),
                    (None, None) => false,
                };
                let primary_down = cut && matches!(pair(0), (Some(x), _) if marks.port_down(u, x));
                if !primary_down && (0..mine.len().max(1)).any(up) {
                    parent.insert(v, u);
                    queue.push_back(v);
                }
            }
        }
        Reach { parent }
    }

    /// The boxes from the start to `to`, in order.
    fn way(&self, to: usize) -> Vec<usize> {
        let mut out = vec![to];
        let mut at = to;
        while let Some(&p) = self.parent.get(&at) {
            if p == at {
                break;
            }
            out.push(p);
            at = p;
        }
        out.reverse();
        out
    }
}

/// Why an ending cannot be judged, where it cannot.
fn unjudged(e: &Ending) -> Option<String> {
    match e {
        Ending::Unmanaged { at, next_hop, .. } => Some(format!(
            "leaves the collected network at {at}, toward {next_hop}"
        )),
        Ending::Insufficient { reason, .. } => Some(reason.clone()),
        Ending::Loop { at } => Some(format!("loops at {at}")),
        _ => None,
    }
}

/// A hop as its device, the port it leaves by and its next hop.
type Step = (String, Option<String>, Option<String>);

/// The devices, ports and next hops of each path.
fn ways(ps: &[CitedPath]) -> BTreeSet<Vec<Step>> {
    ps.iter()
        .map(|p| {
            p.hops
                .iter()
                .map(|h| {
                    (
                        h.hop.device.clone(),
                        h.hop.out_interface.clone(),
                        h.hop.next_hop.clone(),
                    )
                })
                .collect()
        })
        .collect()
}

/// Every address translation on the way, as written.
fn nat(ps: &[CitedPath]) -> BTreeSet<String> {
    ps.iter()
        .flat_map(|p| &p.hops)
        .flat_map(|h| &h.hop.nat)
        .map(|r| serde_json::to_string(r).unwrap_or_default())
        .collect()
}

fn delivered(e: &Ending) -> bool {
    matches!(e, Ending::Delivered { .. })
}

fn denied(e: &Ending) -> bool {
    matches!(e, Ending::Denied { .. })
}

/// What a flow's two traces say happened to it.
pub fn judge(f: &FlowImpact) -> FlowVerdict {
    let is = |ps: &[CitedPath], want: fn(&Ending) -> bool| ps.iter().any(|p| want(&p.ending));
    if f.before.is_empty()
        || f.before
            .iter()
            .all(|p| matches!(p.ending, Ending::Insufficient { .. }))
    {
        let why = f
            .before
            .iter()
            .find_map(|p| unjudged(&p.ending))
            .unwrap_or_else(|| "it could not be traced over the run as collected".into());
        return FlowVerdict::Unjudged { reason: why };
    }
    if f.verdict == Verdict::Unchanged {
        return FlowVerdict::Unchanged;
    }
    if let Some(reason) = f.after.iter().find_map(|p| unjudged(&p.ending)) {
        return FlowVerdict::Unjudged { reason };
    }
    match (is(&f.before, delivered), is(&f.after, delivered)) {
        (_, false) if is(&f.after, denied) && !is(&f.before, denied) => FlowVerdict::VerdictChanged,
        (_, false) => FlowVerdict::NoPathInCollectedRoutes,
        (false, true) => FlowVerdict::VerdictChanged,
        (true, true) if nat(&f.before) != nat(&f.after) => FlowVerdict::NatChanged,
        (true, true) if !f.narrowed.is_empty() && ways(&f.after).is_subset(&ways(&f.before)) => {
            FlowVerdict::EcmpNarrowed
        }
        (true, true) => FlowVerdict::Rerouted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::{Narrowed, Origin};

    fn impact(verdict: Verdict, before: Vec<Ending>, after: Vec<Ending>) -> FlowImpact {
        let paths = |es: Vec<Ending>| {
            es.into_iter()
                .map(|ending| CitedPath {
                    hops: Vec::new(),
                    ending,
                })
                .collect()
        };
        FlowImpact {
            flow: Flow::new("A", "B", Origin::Proposal),
            verdict,
            before: paths(before),
            after: paths(after),
            narrowed: Vec::new(),
            warnings: Vec::new(),
            not_modelled: Vec::new(),
        }
    }

    fn arrived() -> Ending {
        Ending::Delivered {
            device: Some("B".into()),
            endpoint: None,
        }
    }

    #[test]
    fn each_ending_is_judged_and_the_ones_that_cannot_be_say_why() {
        let dropped = || Ending::Dropped {
            at: "A".into(),
            reason: "no route".into(),
        };
        let denied = || Ending::Denied {
            at: "FW".into(),
            policy: None,
        };
        assert_eq!(
            judge(&impact(
                Verdict::Unchanged,
                vec![arrived()],
                vec![arrived()]
            )),
            FlowVerdict::Unchanged
        );
        assert_eq!(
            judge(&impact(Verdict::Stops, vec![arrived()], vec![dropped()])),
            FlowVerdict::NoPathInCollectedRoutes
        );
        assert_eq!(
            judge(&impact(Verdict::Stops, vec![arrived()], vec![denied()])),
            FlowVerdict::VerdictChanged
        );
        assert_eq!(
            judge(&impact(Verdict::Changed, vec![denied()], vec![arrived()])),
            FlowVerdict::VerdictChanged
        );
        let unmanaged = Ending::Unmanaged {
            at: "A".into(),
            next_hop: "192.0.2.1".into(),
            mac: None,
            name: None,
        };
        assert!(
            matches!(judge(&impact(Verdict::Unknown, vec![arrived()], vec![unmanaged])), FlowVerdict::Unjudged { reason } if reason.contains("192.0.2.1"))
        );
        assert!(
            matches!(judge(&impact(Verdict::Stops, vec![arrived()], vec![Ending::Loop { at: "A".into() }])), FlowVerdict::Unjudged { reason } if reason.contains("loops"))
        );
        let insufficient = || Ending::Insufficient {
            at: None,
            reason: "the routing table was not collected".into(),
        };
        assert!(
            matches!(judge(&impact(Verdict::Unknown, vec![insufficient()], vec![insufficient()])), FlowVerdict::Unjudged { reason } if reason.contains("not collected"))
        );
        assert!(matches!(
            judge(&impact(Verdict::Unknown, vec![], vec![])),
            FlowVerdict::Unjudged { .. }
        ));
    }

    #[test]
    fn fewer_of_the_same_ways_is_narrowed_and_another_way_is_rerouted() {
        let hop = |device: &str, out: &str| crate::paths::CitedHop {
            hop: corelens_path::walk::Hop {
                device: device.into(),
                in_interface: None,
                vrf: "default".into(),
                src: "192.0.2.1".into(),
                dst: "198.51.100.1".into(),
                decision: corelens_path::walk::Decision::Lpm,
                matched: None,
                via: Vec::new(),
                out_interface: Some(out.into()),
                next_hop: None,
                next_hop_mac: None,
                next_device: None,
                l2: Vec::new(),
                firewall: None,
                nat: Vec::new(),
                ecmp: 0,
                overlay: None,
                notes: Vec::new(),
                bridged: false,
            },
            cites: Vec::new(),
        };
        let path = |out: &str| CitedPath {
            hops: vec![hop("R1", out)],
            ending: arrived(),
        };
        let mut f = impact(Verdict::Changed, vec![], vec![]);
        f.before = vec![path("Gi1"), path("Gi2")];
        f.after = vec![path("Gi2")];
        f.narrowed = vec![Narrowed {
            device: "R1".into(),
            before: 2,
            after: 1,
            cite: None,
        }];
        assert_eq!(judge(&f), FlowVerdict::EcmpNarrowed);
        f.after = vec![path("Gi3")];
        assert_eq!(judge(&f), FlowVerdict::Rerouted);
    }

    #[test]
    fn every_result_states_its_limits() {
        let s = sweep(&Net::default(), &Run::default(), &Down::default(), &[]);
        assert_eq!(
            s.limits,
            LIMITS.iter().map(|l| l.to_string()).collect::<Vec<_>>()
        );
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["limits"].as_array().unwrap().len(), 4);
        for word in [
            "not withdrawn",
            "not recomputed",
            "Only collected routes",
            "Flows are those named",
        ] {
            assert!(LIMITS.iter().any(|l| l.contains(word)), "{word}");
        }
    }
}
