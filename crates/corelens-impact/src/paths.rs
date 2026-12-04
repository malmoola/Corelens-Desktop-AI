//! The flows of interest re-traced with what a change takes down.
//!
//! A flow is traced over the run as it was collected, and again with the
//! touched interfaces, bundles and devices marked down (`corelens_path`'s
//! what-if). Each flow whose path changes or stops is said to, with the
//! devices whose equal-cost next hops narrow, and every hop of both traces
//! cites the replies it was read from: the device, the command and the
//! time. The what-if knows only the routes and links each device already
//! held, so a real network may reconverge differently, and the warning
//! that says so is kept.

use std::collections::{BTreeMap, BTreeSet};

use corelens_path::walk::{self, DownLink, Ending, Hop, Path, Request, Trace};
use corelens_path::Net;
use corelens_topology::identity::name_key;
use serde::Serialize;

use crate::model::{Change, Cite, Object, Run, Touched};

/// Where a flow of interest was named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Named on the proposal itself.
    Proposal,
    /// A path the project's Diagnose runs were scoped to.
    DiagnoseScope,
    /// A target of one of the document's checks.
    CheckTarget,
}

/// One flow of interest: from a device or address to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Flow {
    pub from: String,
    pub to: String,
    pub vrf: Option<String>,
    pub protocol: Option<String>,
    pub port: Option<u16>,
    pub origin: Origin,
}

impl Flow {
    pub fn new(from: &str, to: &str, origin: Origin) -> Flow {
        Flow { from: from.to_string(), to: to.to_string(), vrf: None, protocol: None, port: None, origin }
    }

    fn same(&self, other: &Flow) -> bool {
        name_key(&self.from) == name_key(&other.from) && name_key(&self.to) == name_key(&other.to) && self.vrf == other.vrf && self.protocol == other.protocol && self.port == other.port
    }
}

/// The flows of interest in the order they are re-traced: those named on
/// the proposal, then the project's Diagnose path scopes, then the
/// document's check targets. A flow named twice is kept where it was
/// named first.
pub fn flows_of_interest(proposal: &[Flow], diagnose: &[Flow], checks: &[Flow]) -> Vec<Flow> {
    let mut out: Vec<Flow> = Vec::new();
    for f in proposal.iter().chain(diagnose).chain(checks) {
        if !out.iter().any(|o| o.same(f)) {
            out.push(f.clone());
        }
    }
    out
}

/// What a change takes down, as the what-if marks it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Down {
    pub links: Vec<DownLink>,
    pub devices: Vec<String>,
    /// Touched objects the re-trace does not model: a setting changed, a
    /// route, a VLAN, an access list. Said, never dropped silently.
    pub not_modelled: Vec<Touched>,
}

impl Down {
    /// An interface, every interface of a range, or a bundle shut down or
    /// removed is down. Nothing else a change touches is modelled.
    pub fn of(touched: &[Touched]) -> Down {
        let mut down = Down::default();
        for t in touched {
            let goes = matches!(t.change, Change::Down | Change::Removed);
            let link = |name: &str| DownLink { device: t.device.clone(), interface: name.to_string() };
            match (&t.object, goes) {
                (Object::Interface { name }, true) | (Object::Lag { name }, true) => down.links.push(link(name)),
                (Object::InterfaceRange { names }, true) => down.links.extend(names.iter().map(|n| link(n))),
                _ => down.not_modelled.push(t.clone()),
            }
        }
        down
    }

    fn is_empty(&self) -> bool {
        self.links.is_empty() && self.devices.is_empty()
    }
}

/// What a flow does once the change is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The same devices, ports and next hops as before.
    Unchanged,
    /// Still delivered, by another way or fewer of them.
    Changed,
    /// Delivered before, and by no path after.
    Stops,
    /// The flow could not be traced over the run as collected, so what the
    /// change does to it is not known.
    Unknown,
}

/// One hop of a trace and the replies it was read from: the routing table
/// lookups and ARP entry on its device, and the MAC table (or, for a step
/// the what-if found again, the trunk table) of each switch after it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CitedHop {
    #[serde(flatten)]
    pub hop: Hop,
    pub cites: Vec<Cite>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CitedPath {
    pub hops: Vec<CitedHop>,
    pub ending: Ending,
}

/// A device whose equal-cost next hops for the flow narrow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Narrowed {
    pub device: String,
    pub before: usize,
    pub after: usize,
    /// The routing table the next hops were read from.
    pub cite: Option<Cite>,
}

/// One flow, before the change and after it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowImpact {
    pub flow: Flow,
    pub verdict: Verdict,
    pub before: Vec<CitedPath>,
    pub after: Vec<CitedPath>,
    pub narrowed: Vec<Narrowed>,
    /// The what-if trace's warnings, the reconvergence warning among them.
    pub warnings: Vec<String>,
}

/// Each flow traced over the run as collected and with `down` marked down.
/// `run` supplies the citations: the reply each table was read from.
pub fn retrace(net: &Net, run: &Run, down: &Down, flows: &[Flow]) -> Vec<FlowImpact> {
    let cites = Cites::of(run);
    flows
        .iter()
        .map(|f| {
            let base = Request { from: f.from.clone(), to: f.to.clone(), vrf: f.vrf.clone(), protocol: f.protocol.clone(), port: f.port, ..Request::default() };
            let before = walk::trace(net, &base);
            let after = if down.is_empty() { before.clone() } else { walk::trace(net, &Request { down_links: down.links.clone(), down_devices: down.devices.clone(), ..base }) };
            let verdict = verdict(&before, &after);
            let narrowed = if verdict == Verdict::Changed { narrowed(&before, &after, &cites) } else { Vec::new() };
            FlowImpact { flow: f.clone(), verdict, before: cites.paths(&before), after: cites.paths(&after), narrowed, warnings: after.warnings.clone() }
        })
        .collect()
}

fn delivered(t: &Trace) -> bool {
    t.paths.iter().any(|p| matches!(p.ending, Ending::Delivered { .. }))
}

fn verdict(before: &Trace, after: &Trace) -> Verdict {
    if before.paths.iter().all(|p| matches!(p.ending, Ending::Insufficient { .. })) {
        return Verdict::Unknown;
    }
    if signature(before) == signature(after) {
        return Verdict::Unchanged;
    }
    if delivered(before) && !delivered(after) {
        return Verdict::Stops;
    }
    Verdict::Changed
}

/// A trace as the devices, ports and next hops of its paths and where each
/// ends: what the change can move. Notes and warnings are left out, since
/// a what-if always adds its own.
fn signature(t: &Trace) -> BTreeSet<String> {
    t.paths.iter().map(path_signature).collect()
}

fn path_signature(p: &Path) -> String {
    let mut s = String::new();
    for h in &p.hops {
        s.push_str(&format!("{}|{:?}|{:?}|{:?}|{:?};", h.device, h.in_interface, h.out_interface, h.next_hop, h.next_device));
        for l in &h.l2 {
            s.push_str(&format!("[{}|{:?}|{:?}|{:?}]", l.device, l.in_port, l.out_port, l.vlan));
        }
    }
    let end = serde_json::to_value(&p.ending).ok().and_then(|v| v.get("kind").and_then(|k| k.as_str()).map(str::to_string)).unwrap_or_default();
    s.push_str(&end);
    s
}

/// A next hop as (out interface, next-hop address).
type NextHop = (Option<String>, Option<String>);

/// Each device's distinct next hops for the flow across a trace's paths.
fn next_hops(t: &Trace) -> BTreeMap<String, BTreeSet<NextHop>> {
    let mut out: BTreeMap<String, BTreeSet<NextHop>> = BTreeMap::new();
    for h in t.paths.iter().flat_map(|p| &p.hops) {
        if h.out_interface.is_some() || h.next_hop.is_some() {
            out.entry(h.device.clone()).or_default().insert((h.out_interface.clone(), h.next_hop.clone()));
        }
    }
    out
}

fn narrowed(before: &Trace, after: &Trace, cites: &Cites) -> Vec<Narrowed> {
    let (b, a) = (next_hops(before), next_hops(after));
    let mut out = Vec::new();
    for (device, was) in &b {
        let now = a.get(device).map(BTreeSet::len).unwrap_or(0);
        if was.len() > 1 && now > 0 && now < was.len() {
            let route = after.paths.iter().flat_map(|p| &p.hops).find(|h| &h.device == device).and_then(|h| h.matched.as_ref());
            out.push(Narrowed { device: device.clone(), before: was.len(), after: now, cite: route.and_then(|m| cites.command(device, &m.command)) });
        }
    }
    out
}

/// The run's replies by device and step, and by device and table.
struct Cites {
    by_command: BTreeMap<(String, String), Cite>,
    by_table: BTreeMap<(String, String), Cite>,
}

impl Cites {
    fn of(run: &Run) -> Cites {
        let (mut by_command, mut by_table) = (BTreeMap::new(), BTreeMap::new());
        for d in &run.devices {
            let dk = name_key(&d.name);
            for (table, rows) in &d.tables {
                for r in rows {
                    by_command.entry((dk.clone(), r.row.command.clone())).or_insert_with(|| r.cite.clone());
                    by_table.entry((dk.clone(), table.clone())).or_insert_with(|| r.cite.clone());
                }
            }
        }
        Cites { by_command, by_table }
    }

    /// The reply a route came from; a forwarding-table route is named `fib:<step>`.
    fn command(&self, device: &str, command: &str) -> Option<Cite> {
        let step = command.strip_prefix("fib:").unwrap_or(command);
        self.by_command.get(&(name_key(device), step.to_string())).cloned()
    }

    fn table(&self, device: &str, table: &str) -> Option<Cite> {
        self.by_table.get(&(name_key(device), table.to_string())).cloned()
    }

    fn hop(&self, h: &Hop) -> Vec<Cite> {
        let mut out: Vec<Cite> = Vec::new();
        let mut add = |c: Option<Cite>| {
            if let Some(c) = c.filter(|c| !out.contains(c)) {
                out.push(c);
            }
        };
        for m in h.matched.iter().chain(&h.via) {
            add(self.command(&h.device, &m.command));
        }
        if h.next_hop_mac.is_some() {
            add(self.table(&h.device, "arp"));
        }
        for l in &h.l2 {
            add(self.table(&l.device, if l.reconverged { "trunk" } else { "mac_table" }));
        }
        out
    }

    fn paths(&self, t: &Trace) -> Vec<CitedPath> {
        t.paths.iter().map(|p| CitedPath { hops: p.hops.iter().map(|h| CitedHop { hop: h.clone(), cites: self.hop(h) }).collect(), ending: p.ending.clone() }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flows_keep_the_order_they_were_named_in_and_each_only_once() {
        let p = [Flow::new("DIST-1", "10.100.0.20", Origin::Proposal)];
        let d = [Flow::new("dist-1", "10.100.0.20", Origin::DiagnoseScope), Flow::new("ACC-1", "10.100.0.20", Origin::DiagnoseScope)];
        let c = [Flow::new("ACC-1", "10.100.0.20", Origin::CheckTarget), Flow::new("CORE-1", "10.10.0.101", Origin::CheckTarget)];
        let out = flows_of_interest(&p, &d, &c);
        let got: Vec<(&str, &str, Origin)> = out.iter().map(|f| (f.from.as_str(), f.to.as_str(), f.origin)).collect();
        assert_eq!(got, vec![("DIST-1", "10.100.0.20", Origin::Proposal), ("ACC-1", "10.100.0.20", Origin::DiagnoseScope), ("CORE-1", "10.10.0.101", Origin::CheckTarget)]);
    }

    #[test]
    fn only_ports_and_bundles_shut_or_removed_are_marked_down() {
        let t = |object: Object, change: Change| Touched { device: "DIST-1".into(), object, change };
        let down = Down::of(&[
            t(Object::Interface { name: "Twe1/1/1".into() }, Change::Down),
            t(Object::InterfaceRange { names: vec!["Gi1/0/1".into(), "Gi1/0/2".into()] }, Change::Removed),
            t(Object::Lag { name: "Po11".into() }, Change::Down),
            t(Object::Interface { name: "Twe1/1/2".into() }, Change::Changed),
            t(Object::Vlan { vlan: 30 }, Change::Removed),
        ]);
        let names: Vec<&str> = down.links.iter().map(|l| l.interface.as_str()).collect();
        assert_eq!(names, vec!["Twe1/1/1", "Gi1/0/1", "Gi1/0/2", "Po11"]);
        assert!(down.links.iter().all(|l| l.device == "DIST-1"));
        assert_eq!(down.not_modelled.len(), 2);
    }
}
