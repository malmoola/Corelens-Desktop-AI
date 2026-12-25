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

use corelens_path::walk::{
    self, svi_vlan, DownLink, Ending, Hop, L2Step, Path, Request, Trace, VlanOff,
};
use corelens_path::Net;
use corelens_topology::identity::name_key;
use corelens_topology::ifname::key as port_key;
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
        Flow {
            from: from.to_string(),
            to: to.to_string(),
            vrf: None,
            protocol: None,
            port: None,
            origin,
        }
    }

    fn same(&self, other: &Flow) -> bool {
        name_key(&self.from) == name_key(&other.from)
            && name_key(&self.to) == name_key(&other.to)
            && self.vrf == other.vrf
            && self.protocol == other.protocol
            && self.port == other.port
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
            let link = |name: &str| DownLink {
                device: t.device.clone(),
                interface: name.to_string(),
            };
            match (&t.object, goes) {
                (Object::Interface { name }, true) | (Object::Lag { name }, true) => {
                    down.links.push(link(name))
                }
                (Object::InterfaceRange { names }, true) => {
                    down.links.extend(names.iter().map(|n| link(n)))
                }
                // The device's SSH server and keys carry no traffic.
                (Object::ManagementPlane, _) => {}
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
    /// Delivered before, and after dropped, denied or looping on every path.
    Stops,
    /// What the change does to the flow is not known: it could not be
    /// traced over the run as collected; after the change it leaves the
    /// collected network or needs tables that were not collected; or the
    /// change touches something on its path the re-trace does not model.
    Unknown,
}

/// One hop of a trace and the replies it was read from: the routing table
/// lookups and ARP entry on its device, and the MAC table of each switch
/// after it — or, for a step the what-if found again, the trunk or VLAN
/// table that says its ports carry the VLAN, and the MAC table for the
/// port the host was learned on.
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
    /// Touched objects the re-trace does not model on a device the flow
    /// crosses (for a VLAN, where it crosses in that VLAN). Any makes an
    /// otherwise unchanged flow `Unknown`.
    pub not_modelled: Vec<Touched>,
}

/// Each flow traced over the run as collected and with `down` marked down.
/// `run` supplies the citations: the reply each table was read from.
pub fn retrace(net: &Net, run: &Run, down: &Down, flows: &[Flow]) -> Vec<FlowImpact> {
    let cites = Cites::of(run);
    retrace_over((net, &cites), (net, &cites), down, &[], flows, true)
}

/// Each flow traced over the model as collected, `before`, and again over
/// the model a proposed change was applied to, `after`, with `down` marked
/// down there and the VLANs `vlans_off` took off trunks found again as the
/// spanning tree would. Each model's run cites its own hops: the after
/// model's rows the change added are cited as it cites them.
pub fn retrace_models(
    before: (&Net, &Run),
    after: (&Net, &Run),
    down: &Down,
    vlans_off: &[VlanOff],
    flows: &[Flow],
) -> Vec<FlowImpact> {
    let (cb, ca) = (Cites::of(before.1), Cites::of(after.1));
    retrace_over(
        (before.0, &cb),
        (after.0, &ca),
        down,
        vlans_off,
        flows,
        false,
    )
}

fn retrace_over(
    before_model: (&Net, &Cites),
    after_model: (&Net, &Cites),
    down: &Down,
    vlans_off: &[VlanOff],
    flows: &[Flow],
    same_model: bool,
) -> Vec<FlowImpact> {
    let (net, cites) = before_model;
    let (after_net, after_cites) = after_model;
    flows
        .iter()
        .map(|f| {
            let base = Request {
                from: f.from.clone(),
                to: f.to.clone(),
                vrf: f.vrf.clone(),
                protocol: f.protocol.clone(),
                port: f.port,
                ..Request::default()
            };
            let before = walk::trace(net, &base);
            let after = if same_model && down.is_empty() {
                before.clone()
            } else {
                walk::trace(
                    after_net,
                    &Request {
                        down_links: down.links.clone(),
                        down_devices: down.devices.clone(),
                        vlans_off: vlans_off.to_vec(),
                        ..base
                    },
                )
            };
            let not_modelled: Vec<Touched> = down
                .not_modelled
                .iter()
                .filter(|t| on_path(t, &before) || on_path(t, &after))
                .cloned()
                .collect();
            let verdict = match verdict(&before, &after) {
                Verdict::Unchanged if !not_modelled.is_empty() => Verdict::Unknown,
                v => v,
            };
            let narrowed = if verdict == Verdict::Changed {
                narrowed(&before, &after, after_cites)
            } else {
                Vec::new()
            };
            FlowImpact {
                flow: f.clone(),
                verdict,
                before: cites.paths(net, &before),
                after: after_cites.paths(after_net, &after),
                narrowed,
                warnings: after.warnings.clone(),
                not_modelled,
            }
        })
        .collect()
}

/// Whether a touched object is on a trace: its device is a hop or a switch
/// between hops, and for a VLAN, the flow crosses that device in it.
fn on_path(t: &Touched, trace: &Trace) -> bool {
    let dev = name_key(&t.device);
    let vlan = match &t.object {
        Object::Vlan { vlan } | Object::TrunkVlan { vlan, .. } => Some(vlan.to_string()),
        _ => None,
    };
    let l2_in = |l: &L2Step| {
        name_key(&l.device) == dev && vlan.as_ref().is_none_or(|v| l.vlan.as_ref() == Some(v))
    };
    let mut leg = trace.source.iter().flat_map(|s| &s.leg);
    let mut hops = trace.paths.iter().flat_map(|p| &p.hops);
    leg.any(l2_in)
        || hops.any(|h| {
            // The gateway two hosts of one subnet pass by is not on the way.
            let routed_in = !h.bridged
                && name_key(&h.device) == dev
                && match &vlan {
                    None => true,
                    Some(v) => [&h.in_interface, &h.out_interface]
                        .iter()
                        .any(|i| i.as_deref().and_then(svi_vlan).as_ref() == Some(v)),
                };
            routed_in || h.l2.iter().any(l2_in)
        })
}

fn delivered(t: &Trace) -> bool {
    t.paths
        .iter()
        .any(|p| matches!(p.ending, Ending::Delivered { .. }))
}

fn verdict(before: &Trace, after: &Trace) -> Verdict {
    if before
        .paths
        .iter()
        .all(|p| matches!(p.ending, Ending::Insufficient { .. }))
    {
        return Verdict::Unknown;
    }
    if signature(before) == signature(after) {
        return Verdict::Unchanged;
    }
    if delivered(before) && !delivered(after) {
        // Only an ending that says the packet goes no further is a stop;
        // leaving the collected network, or tables not collected, is not.
        let stops = after.paths.iter().all(|p| {
            matches!(
                p.ending,
                Ending::Dropped { .. } | Ending::Denied { .. } | Ending::Loop { .. }
            )
        });
        return if stops {
            Verdict::Stops
        } else {
            Verdict::Unknown
        };
    }
    Verdict::Changed
}

/// A trace as the devices, ports and next hops of its paths and where each
/// ends: what the change can move. Notes and warnings are left out, since
/// a what-if always adds its own.
fn signature(t: &Trace) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = t.paths.iter().map(path_signature).collect();
    // The source's own way to the first device moves with the change too.
    if let Some(s) = &t.source {
        out.insert(format!(
            "source:{}",
            s.leg.iter().map(l2_signature).collect::<String>()
        ));
    }
    out
}

fn l2_signature(l: &L2Step) -> String {
    format!(
        "[{}|{:?}|{:?}|{:?}]",
        l.device, l.in_port, l.out_port, l.vlan
    )
}

fn path_signature(p: &Path) -> String {
    let mut s = String::new();
    for h in &p.hops {
        // Which gateway two hosts of one subnet pass by changes nothing.
        if !h.bridged {
            s.push_str(&format!(
                "{}|{:?}|{:?}|{:?}|{:?};",
                h.device, h.in_interface, h.out_interface, h.next_hop, h.next_device
            ));
        }
        // What a firewall does with it, not which of its rules says so: a
        // rule added ahead renumbers the ones after it.
        if let Some(f) = &h.firewall {
            s.push_str(&format!("fw:{:?};", f.verdict));
        }
        for r in &h.nat {
            s.push_str(&format!("nat:{}>{};", r.field, r.now));
        }
        for l in &h.l2 {
            s.push_str(&l2_signature(l));
        }
    }
    let end = serde_json::to_value(&p.ending)
        .ok()
        .and_then(|v| v.get("kind").and_then(|k| k.as_str()).map(str::to_string))
        .unwrap_or_default();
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
            out.entry(h.device.clone())
                .or_default()
                .insert((h.out_interface.clone(), h.next_hop.clone()));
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
            let route = after
                .paths
                .iter()
                .flat_map(|p| &p.hops)
                .find(|h| &h.device == device)
                .and_then(|h| h.matched.as_ref());
            out.push(Narrowed {
                device: device.clone(),
                before: was.len(),
                after: now,
                cite: route.and_then(|m| cites.command(device, &m.command)),
            });
        }
    }
    out
}

/// The run's replies by device and step, and by device and table, and
/// the rows of the firewall rules and NAT rules a trace names by label.
struct Cites {
    by_command: BTreeMap<(String, String), Cite>,
    by_table: BTreeMap<(String, String), Cite>,
    by_rule: BTreeMap<(String, &'static str, String), Vec<Cite>>,
}

/// A policy row's label as the path model names the rule that decided:
/// its name and line, its name, or its number.
fn policy_label(r: &corelens_topology::Row) -> Option<String> {
    let seq = r.get("seq").map(str::trim).unwrap_or("");
    match (r.get("name").map(str::trim), seq.is_empty()) {
        (Some(n), true) => Some(n.to_string()),
        (Some(n), false) if n != seq => Some(format!("{n} ({seq})")),
        (Some(n), false) => Some(n.to_string()),
        (None, false) => Some(format!("policy {seq}")),
        (None, true) => None,
    }
}

impl Cites {
    fn of(run: &Run) -> Cites {
        let (mut by_command, mut by_table) = (BTreeMap::new(), BTreeMap::new());
        let mut by_rule: BTreeMap<(String, &'static str, String), Vec<Cite>> = BTreeMap::new();
        for d in &run.devices {
            let dk = name_key(&d.name);
            for (table, rows) in &d.tables {
                for r in rows {
                    by_command
                        .entry((dk.clone(), r.row.command.clone()))
                        .or_insert_with(|| r.cite.clone());
                    by_table
                        .entry((dk.clone(), table.clone()))
                        .or_insert_with(|| r.cite.clone());
                    let rule = match table.as_str() {
                        "fw_policy" => policy_label(&r.row).map(|l| ("fw_policy", l)),
                        "nat_rule" => r.row.get("seq").map(|s| {
                            (
                                "nat_rule",
                                corelens_path::firewall::nat_label(
                                    s,
                                    r.row
                                        .extra
                                        .get("nat_section_number")
                                        .and_then(|v| v.as_str()),
                                ),
                            )
                        }),
                        _ => None,
                    };
                    if let Some((t, label)) = rule {
                        let cites = by_rule.entry((dk.clone(), t, label)).or_default();
                        if !cites.contains(&r.cite) {
                            cites.push(r.cite.clone());
                        }
                    }
                }
            }
        }
        Cites {
            by_command,
            by_table,
            by_rule,
        }
    }

    /// The rows of the rule a trace names on a device: its own where the
    /// label names one, else the table it was looked for in.
    fn rule(&self, device: &str, table: &'static str, label: &str) -> Vec<Cite> {
        match self
            .by_rule
            .get(&(name_key(device), table, label.to_string()))
        {
            Some(c) => c.clone(),
            None => self.table(device, table).into_iter().collect(),
        }
    }

    /// The reply a route came from; a forwarding-table route is named `fib:<step>`.
    fn command(&self, device: &str, command: &str) -> Option<Cite> {
        let step = command.strip_prefix("fib:").unwrap_or(command);
        self.by_command
            .get(&(name_key(device), step.to_string()))
            .cloned()
    }

    fn table(&self, device: &str, table: &str) -> Option<Cite> {
        self.by_table
            .get(&(name_key(device), table.to_string()))
            .cloned()
    }

    fn hop(&self, net: &Net, h: &Hop) -> Vec<Cite> {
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
        if let Some(policy) = h.firewall.as_ref().and_then(|f| f.policy.as_deref()) {
            for c in self.rule(&h.device, "fw_policy", policy) {
                add(Some(c));
            }
        }
        for r in &h.nat {
            for c in self.rule(&h.device, "nat_rule", &r.rule) {
                add(Some(c));
            }
        }
        for l in &h.l2 {
            if !l.reconverged {
                add(self.table(&l.device, "mac_table"));
                continue;
            }
            for table in self.reconverged(net, l) {
                add(self.table(&l.device, table));
            }
        }
        out
    }

    /// The tables a step found again was decided by, port by port: a
    /// trunk's allowed list, the VLAN table or the interface's access VLAN
    /// for a port the VLAN crosses, and the MAC table for the edge port the
    /// host was learned on.
    fn reconverged(&self, net: &Net, l: &L2Step) -> Vec<&'static str> {
        let Some(b) = net.find_box(&l.device) else {
            return Vec::new();
        };
        let bx = &net.boxes[b];
        let mut out = Vec::new();
        for p in [&l.in_port, &l.out_port].into_iter().flatten() {
            let k = port_key(p);
            let table = if net.across(b, p).is_none() {
                "mac_table"
            } else if bx.trunk_vlans.contains_key(&k) {
                "trunk"
            } else if self.table(&l.device, "vlan").is_some()
                && bx.vlan_ports.values().any(|ports| ports.contains(&k))
            {
                "vlan"
            } else {
                "interface"
            };
            if !out.contains(&table) {
                out.push(table);
            }
        }
        out
    }

    /// Each hop with its replies; the first, where FHRP chose it, with
    /// the FHRP rows it was chosen by.
    fn paths(&self, net: &Net, t: &Trace) -> Vec<CitedPath> {
        let fhrp: Vec<Cite> = t
            .source
            .iter()
            .flat_map(|s| &s.fhrp_read)
            .filter_map(|(device, step)| self.command(device, step))
            .collect();
        t.paths
            .iter()
            .map(|p| {
                let hops = p
                    .hops
                    .iter()
                    .enumerate()
                    .map(|(n, h)| {
                        let mut cites = self.hop(net, h);
                        if n == 0 {
                            for c in &fhrp {
                                if !cites.contains(c) {
                                    cites.push(c.clone());
                                }
                            }
                        }
                        CitedHop {
                            hop: h.clone(),
                            cites,
                        }
                    })
                    .collect();
                CitedPath {
                    hops,
                    ending: p.ending.clone(),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trace(endings: Vec<Ending>) -> Trace {
        Trace {
            from: "A".into(),
            to: "B".into(),
            source: None,
            paths: endings
                .into_iter()
                .map(|ending| Path {
                    hops: Vec::new(),
                    ending,
                })
                .collect(),
            warnings: Vec::new(),
            truncated: false,
        }
    }

    #[test]
    fn a_flow_stops_only_where_the_trace_after_says_it_ends() {
        let delivered = || Ending::Delivered {
            device: Some("B".into()),
            endpoint: None,
        };
        let dropped = || Ending::Dropped {
            at: "A".into(),
            reason: "no route".into(),
        };
        let unmanaged = || Ending::Unmanaged {
            at: "A".into(),
            next_hop: "192.0.2.1".into(),
            mac: None,
            name: None,
        };
        let insufficient = || Ending::Insufficient {
            at: Some("A".into()),
            reason: "not collected".into(),
        };
        let before = trace(vec![delivered()]);
        assert_eq!(verdict(&before, &trace(vec![dropped()])), Verdict::Stops);
        assert_eq!(
            verdict(
                &before,
                &trace(vec![Ending::Denied {
                    at: "A".into(),
                    policy: None
                }])
            ),
            Verdict::Stops
        );
        assert_eq!(
            verdict(&before, &trace(vec![Ending::Loop { at: "A".into() }])),
            Verdict::Stops
        );
        // Leaving the collected network, or a table not collected, is not a stop.
        assert_eq!(
            verdict(&before, &trace(vec![unmanaged()])),
            Verdict::Unknown
        );
        assert_eq!(
            verdict(&before, &trace(vec![insufficient()])),
            Verdict::Unknown
        );
        assert_eq!(
            verdict(&before, &trace(vec![dropped(), unmanaged()])),
            Verdict::Unknown
        );
    }

    #[test]
    fn flows_keep_the_order_they_were_named_in_and_each_only_once() {
        let p = [Flow::new("DIST-1", "10.100.0.20", Origin::Proposal)];
        let d = [
            Flow::new("dist-1", "10.100.0.20", Origin::DiagnoseScope),
            Flow::new("ACC-1", "10.100.0.20", Origin::DiagnoseScope),
        ];
        let c = [
            Flow::new("ACC-1", "10.100.0.20", Origin::CheckTarget),
            Flow::new("CORE-1", "10.10.0.101", Origin::CheckTarget),
        ];
        let out = flows_of_interest(&p, &d, &c);
        let got: Vec<(&str, &str, Origin)> = out
            .iter()
            .map(|f| (f.from.as_str(), f.to.as_str(), f.origin))
            .collect();
        assert_eq!(
            got,
            vec![
                ("DIST-1", "10.100.0.20", Origin::Proposal),
                ("ACC-1", "10.100.0.20", Origin::DiagnoseScope),
                ("CORE-1", "10.10.0.101", Origin::CheckTarget)
            ]
        );
    }

    #[test]
    fn only_ports_and_bundles_shut_or_removed_are_marked_down() {
        let t = |object: Object, change: Change| Touched {
            device: "DIST-1".into(),
            object,
            change,
        };
        let down = Down::of(&[
            t(
                Object::Interface {
                    name: "Twe1/1/1".into(),
                },
                Change::Down,
            ),
            t(
                Object::InterfaceRange {
                    names: vec!["Gi1/0/1".into(), "Gi1/0/2".into()],
                },
                Change::Removed,
            ),
            t(
                Object::Lag {
                    name: "Po11".into(),
                },
                Change::Down,
            ),
            t(
                Object::Interface {
                    name: "Twe1/1/2".into(),
                },
                Change::Changed,
            ),
            t(Object::Vlan { vlan: 30 }, Change::Removed),
        ]);
        let names: Vec<&str> = down.links.iter().map(|l| l.interface.as_str()).collect();
        assert_eq!(names, vec!["Twe1/1/1", "Gi1/0/1", "Gi1/0/2", "Po11"]);
        assert!(down.links.iter().all(|l| l.device == "DIST-1"));
        assert_eq!(down.not_modelled.len(), 2);
    }
}
