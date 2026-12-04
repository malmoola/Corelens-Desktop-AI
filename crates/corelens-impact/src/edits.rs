//! A proposed change applied to the model of a run: what breaks if these
//! lines were applied, for the line kinds the model can represent.
//!
//! The objects a proposal's lines touch ([`Touched`], with the line that
//! touches each) become [`Edit`]s. The edits are applied to a copy of the
//! run's rows, the ones [`corelens_path::Net::build`] reads, and the model
//! is built again from them: a built model is never changed in place.
//!
//! - **An interface shut down** keeps its rows, marked administratively
//!   down, and loses its connected and local routes, its ARP entries, the
//!   MAC addresses learned on it and its FHRP groups. Its addresses no
//!   longer answer: they leave its address rows and every device's ARP
//!   table. It is also marked down for the re-trace, as a link failure is.
//! - **A VLAN added to or removed from a trunk's allowed list** changes the
//!   trunk's allowed and active lists. A frame the MAC tables send over the
//!   trunk in a VLAN taken off it takes the way the spanning tree would
//!   find again, as over a port marked down.
//! - **A static route added or removed** adds or removes the route in the
//!   routing table and the forwarding table, where each was collected. A
//!   route added is cited as proposed, not collected.
//!
//! Every other line is [`Edit::Unknown`] with the reason, and the result
//! says how many of the lines were modelled. A result never says nothing
//! breaks while any line was not modelled: a flow it would call unchanged
//! is not judged.
//!
//! The flows of interest are traced over the model as collected and over
//! the model with the change applied, and judged as the failure sweep
//! judges them; what the change takes down is swept as a failure is.
//!
//! Pure and deterministic. Nothing here contacts a device or changes a
//! configuration: a proposed change is applied to the model only.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use corelens_path::model::proto_word;
use corelens_path::walk::{DownLink, Ending, VlanOff};
use corelens_path::Net;
use corelens_topology::identity::{name_key, split_prefix};
use corelens_topology::ifname::key as port_key;
use corelens_topology::{DeviceIn, Row};
use serde::Serialize;

use crate::model::{vlan_list, vlan_of, Change, Cite, CitedRow, Object, Run, Touched};
use crate::paths::{retrace_models, Down, Flow};
use crate::sweep::{self, FlowSweep, FlowVerdict, LostPrefix};

/// How a row the change adds is cited, followed by the line that adds it:
/// it was proposed, never read from a device.
pub const PROPOSED: &str = "proposed, not collected: ";

/// What applying a change to the model does not do, said with every
/// result after the failure sweep's own limits.
pub const CHANGE_LIMIT: &str = "Only the lines modelled are applied, and only to the run's rows: a line the model cannot represent is listed as not modelled and what it would do is not shown. Nothing is sent to a device.";

/// One line of a proposal as the configuration mapping read it: the block
/// it is in, the line, and the objects it touches. A line with no object,
/// or one the mapping could not read, touches none.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProposedLine {
    pub block: Option<String>,
    pub line: String,
    pub touched: Vec<Touched>,
    /// Why the line could not be read for what it touches, where that is
    /// known: said as the line's reason when it touches nothing.
    pub unread: Option<String>,
}

/// The mapping's entries as lines: one per block and line, in the order
/// they come, with every object each touches. `None` is a line whose
/// object could not be said.
pub fn lines_of(mapped: impl IntoIterator<Item = (Option<String>, String, Option<Touched>)>) -> Vec<ProposedLine> {
    let mut out: Vec<ProposedLine> = Vec::new();
    for (block, line, touched) in mapped {
        let i = match out.iter().position(|l| l.block == block && l.line == line) {
            Some(i) => i,
            None => {
                out.push(ProposedLine { block, line, touched: Vec::new(), unread: None });
                out.len() - 1
            }
        };
        if let Some(t) = touched {
            if !out[i].touched.contains(&t) {
                out[i].touched.push(t);
            }
        }
    }
    out
}

/// One edit of the model a line makes, or why the line is not modelled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Edit {
    /// The interface is shut down.
    InterfaceShutdown { interface: String },
    /// The VLAN is added to the trunk's allowed list.
    TrunkVlanAdd { interface: String, vlan: u16 },
    /// The VLAN is removed from the trunk's allowed list.
    TrunkVlanRemove { interface: String, vlan: u16 },
    /// A static route is added. `vrf` is empty for the global table.
    StaticRouteAdd { vrf: String, prefix: String, next_hop: Option<String>, interface: Option<String>, distance: Option<u8> },
    /// A static route is removed: the one through `next_hop` or out of
    /// `interface`, where the line names one.
    StaticRouteRemove { vrf: String, prefix: String, next_hop: Option<String>, interface: Option<String> },
    /// Not modelled, and why.
    Unknown { reason: String },
}

/// One line, the edits it makes, and whether all of them were modelled.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineEdit {
    pub block: Option<String>,
    pub line: String,
    pub edits: Vec<Edit>,
    /// Every edit of the line was applied to the model.
    pub modelled: bool,
    /// What applying it found, where that needs saying: a static route
    /// left out of the forwarding table by one with a lower distance.
    pub note: Option<String>,
}

/// Whether a prefix appears in, or leaves, a device's routing table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteMove {
    Added,
    Removed,
}

/// A route the change adds to or removes from the edited device's tables.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteChange {
    pub device: String,
    pub vrf: String,
    /// `10.9.0.0/16`.
    pub prefix: String,
    pub change: RouteMove,
    /// The proposed line that makes it.
    pub line: String,
    /// A route removed: the reply it was read from. A route added: the
    /// proposed line, cited as proposed, not collected.
    pub cites: Vec<Cite>,
}

/// A proposed change applied to a run's model.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSweep {
    /// The failure sweep's [`sweep::LIMITS`], then [`CHANGE_LIMIT`].
    pub limits: Vec<String>,
    /// The device the lines are for, as the run names it.
    pub device: String,
    /// How many of the lines were modelled, of how many.
    pub modelled: usize,
    pub lines: usize,
    /// "k of n lines modelled", and, when not all were, that the rest is
    /// not shown.
    pub summary: String,
    pub edits: Vec<LineEdit>,
    /// What the change takes down: the interfaces it shuts.
    pub down: Down,
    /// The routes the change adds or removes on the device.
    pub routes: Vec<RouteChange>,
    /// The prefixes that lose their way with what the change takes down,
    /// as the failure sweep says them.
    pub prefixes: Vec<LostPrefix>,
    /// The flows of interest, before the change and after it, judged.
    pub flows: Vec<FlowSweep>,
}

/// The sentence that says how much of the change the model holds.
pub fn summary(modelled: usize, lines: usize) -> String {
    let noun = if lines == 1 { "line" } else { "lines" };
    if modelled < lines {
        format!("{modelled} of {lines} {noun} modelled; the rest not shown.")
    } else {
        format!("{modelled} of {lines} {noun} modelled.")
    }
}

/// The edits one line makes.
pub fn edits_of(line: &ProposedLine) -> Vec<Edit> {
    if line.touched.is_empty() {
        return vec![Edit::Unknown { reason: line.unread.clone().unwrap_or_else(|| "The line names nothing the model holds.".into()) }];
    }
    line.touched.iter().flat_map(|t| edit_of(t, &line.line)).collect()
}

fn unknown(reason: &str) -> Vec<Edit> {
    vec![Edit::Unknown { reason: reason.to_string() }]
}

fn edit_of(t: &Touched, line: &str) -> Vec<Edit> {
    match (&t.object, t.change) {
        (Object::Interface { name }, Change::Down) => vec![Edit::InterfaceShutdown { interface: name.clone() }],
        (Object::InterfaceRange { names }, Change::Down) => names.iter().map(|n| Edit::InterfaceShutdown { interface: n.clone() }).collect(),
        (Object::Interface { .. } | Object::InterfaceRange { .. }, _) => unknown("An interface setting other than shutdown is not modelled."),
        (Object::TrunkVlan { interface, vlan }, Change::Removed) => vec![Edit::TrunkVlanRemove { interface: interface.clone(), vlan: *vlan }],
        (Object::TrunkVlan { interface, vlan }, Change::Changed) => vec![Edit::TrunkVlanAdd { interface: interface.clone(), vlan: *vlan }],
        (Object::TrunkVlan { .. }, Change::Down) => unknown("A trunk's VLAN shut down is not modelled."),
        (Object::Route { vrf, prefix, mask }, change) => {
            let prefix = format!("{prefix}/{mask}");
            let Some(r) = route_words(line) else { return unknown("The static route's next hop or interface could not be read from the line.") };
            match change {
                Change::Removed => vec![Edit::StaticRouteRemove { vrf: vrf.clone(), prefix, next_hop: r.next_hop, interface: r.interface }],
                _ => vec![Edit::StaticRouteAdd { vrf: vrf.clone(), prefix, next_hop: r.next_hop, interface: r.interface, distance: r.distance }],
            }
        }
        (Object::Vlan { .. }, _) => unknown("A VLAN created or removed is not modelled."),
        (Object::RoutingProcess { .. }, _) => unknown("A routing process's configuration is not modelled: routing protocols are not recomputed."),
        (Object::Acl { .. } | Object::Policy { .. } | Object::NatRule { .. }, _) => unknown("Access lists, firewall policies and NAT rules are not modelled."),
        (Object::FhrpGroup { .. }, _) => unknown("An FHRP group's settings are not modelled."),
        (Object::Lag { .. }, _) => unknown("A bundle's membership is not modelled."),
        (Object::Vrf { .. }, _) => unknown("An interface moved into or out of a VRF, or a VRF's definition, is not modelled."),
    }
}

/// A static route line's way out, after its prefix and mask.
#[derive(Debug, Default, PartialEq)]
struct RouteWords {
    interface: Option<String>,
    next_hop: Option<String>,
    distance: Option<u8>,
}

/// `ip route [vrf V] P M [interface] [next hop] [distance] [name …]`, and
/// IPv6's `ipv6 route [vrf V] P/len …`.
fn route_words(line: &str) -> Option<RouteWords> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let lower = |i: usize| w.get(i).map(|x| x.to_ascii_lowercase()).unwrap_or_default();
    let mut i = match (lower(0).as_str(), lower(1).as_str()) {
        ("ip" | "ipv6", "route") => 2,
        _ => return None,
    };
    if lower(i) == "vrf" {
        i += 2;
    }
    // The prefix, and an IPv4 mask as its own word.
    i += if w.get(i)?.contains('/') { 1 } else { 2 };
    let mut out = RouteWords::default();
    let keyword = |x: &str| ["name", "tag", "permanent", "track", "global", "multicast", "dhcp"].contains(&x.to_ascii_lowercase().as_str());
    if let Some(x) = w.get(i).filter(|x| x.starts_with(|c: char| c.is_ascii_alphabetic()) && !keyword(x) && x.parse::<IpAddr>().is_err()) {
        out.interface = Some(x.to_string());
        i += 1;
    }
    if let Some(x) = w.get(i).filter(|x| x.parse::<IpAddr>().is_ok()) {
        out.next_hop = Some(x.to_string());
        i += 1;
    }
    if let Some(d) = w.get(i).and_then(|x| x.parse::<u8>().ok()) {
        out.distance = Some(d);
    }
    (out.interface.is_some() || out.next_hop.is_some()).then_some(out)
}

/// A row of a table, whether it carries its cite or not.
trait RowOf {
    fn row(&self) -> &Row;
    fn row_mut(&mut self) -> &mut Row;
}

impl RowOf for Row {
    fn row(&self) -> &Row {
        self
    }
    fn row_mut(&mut self) -> &mut Row {
        self
    }
}

impl RowOf for CitedRow {
    fn row(&self) -> &Row {
        &self.row
    }
    fn row_mut(&mut self) -> &mut Row {
        &mut self.row
    }
}

type Tables<R> = BTreeMap<String, Vec<R>>;

/// What one edit did to one device's tables.
#[derive(Default)]
struct Done {
    /// The edit found what it edits.
    found: bool,
    /// Rows removed from the routing tables, as (table, row).
    removed: Vec<(String, Row)>,
    /// Addresses of an interface shut down: they no longer answer.
    silenced: Vec<IpAddr>,
    note: Option<String>,
}

fn same_port(a: &str, b: &str) -> bool {
    port_key(a) == port_key(b)
}

/// The rows of `table` whose `column` names the port.
fn on_port(r: &Row, column: &str, port: &str) -> bool {
    r.get(column).is_some_and(|p| p.split([',', ' ']).map(str::trim).filter(|p| !p.is_empty()).any(|p| same_port(p, port)))
}

/// The VRF a route row is in; the global table is empty.
fn vrf_of(r: &Row) -> String {
    match r.get("vrf").map(str::trim) {
        None | Some("default") | Some("global") => String::new(),
        Some(v) => v.to_string(),
    }
}

/// A prefix as an address and a length.
fn net_of(prefix: &str, mask: Option<&str>) -> Option<(IpAddr, u8)> {
    let (a, len) = split_prefix(prefix, mask);
    Some((a.parse().ok()?, len?))
}

fn route_is(r: &Row, vrf: &str, net: (IpAddr, u8)) -> bool {
    vrf_of(r) == vrf && r.get("prefix").and_then(|p| net_of(p, r.get("mask"))) == Some(net)
}

/// A VLAN list written back: `10,20,30-32`, or `none`.
fn vlan_text(set: &BTreeSet<u16>) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut it = set.iter().copied().peekable();
    while let Some(a) = it.next() {
        let mut z = a;
        while it.peek() == Some(&(z + 1)) {
            z = it.next().unwrap_or(z);
        }
        out.push(if z > a { format!("{a}-{z}") } else { a.to_string() });
    }
    if out.is_empty() {
        "none".into()
    } else {
        out.join(",")
    }
}

/// The distance a route row was installed with, by its column or, failing
/// that, its protocol's usual one.
fn distance_of(r: &Row) -> u32 {
    let given = r.get("ad").or_else(|| r.extra.get("distance").and_then(|v| v.as_str())).and_then(|v| v.trim().parse().ok());
    given.unwrap_or_else(|| match proto_word(r.get("proto").unwrap_or("")).as_str() {
        "connected" | "local" => 0,
        "static" => 1,
        "eigrp" => 90,
        "ospf" => 110,
        "rip" => 120,
        "bgp" => 20,
        _ => 255,
    })
}

/// One edit applied to one device's tables. `proposed` makes a row the
/// change adds, with its cite where the tables carry one.
fn apply_edit<R: RowOf + Clone>(tables: &mut Tables<R>, edit: &Edit, line: &str, proposed: &dyn Fn(Row) -> R) -> Done {
    let mut done = Done::default();
    match edit {
        Edit::InterfaceShutdown { interface } => {
            for r in tables.get_mut("interface").into_iter().flatten() {
                let row = r.row_mut();
                if row.get("name").is_some_and(|n| same_port(n, interface)) {
                    done.found = true;
                    row.columns.insert("admin".into(), "administratively down".into());
                    row.columns.insert("oper".into(), "down".into());
                }
            }
            if let Some(rows) = tables.get_mut("ip_address") {
                rows.retain(|r| {
                    let goes = on_port(r.row(), "interface", interface);
                    if goes {
                        done.found = true;
                        done.silenced.extend(r.row().get("ip").and_then(|a| split_prefix(a, None).0.parse::<IpAddr>().ok()));
                    }
                    !goes
                });
            }
            for table in ["route", "fib"] {
                if let Some(rows) = tables.get_mut(table) {
                    rows.retain(|r| {
                        let row = r.row();
                        let ifaces = row.list("interface");
                        let attached = matches!(proto_word(row.get("proto").unwrap_or("")).as_str(), "connected" | "local");
                        let goes = attached && !ifaces.is_empty() && ifaces.iter().all(|i| same_port(i, interface));
                        if goes {
                            done.removed.push((table.to_string(), row.clone()));
                        }
                        !goes
                    });
                }
            }
            for table in ["arp", "mac_table", "fhrp"] {
                if let Some(rows) = tables.get_mut(table) {
                    rows.retain(|r| !on_port(r.row(), "interface", interface));
                }
            }
        }
        Edit::TrunkVlanAdd { interface, vlan } | Edit::TrunkVlanRemove { interface, vlan } => {
            let add = matches!(edit, Edit::TrunkVlanAdd { .. });
            let exists = tables.get("vlan").into_iter().flatten().any(|r| r.row().get("vlan_id").and_then(vlan_of) == Some(*vlan));
            for r in tables.get_mut("trunk").into_iter().flatten() {
                let row = r.row_mut();
                if !row.get("interface").is_some_and(|n| same_port(n, interface)) {
                    continue;
                }
                done.found = true;
                // The forwarding list is spanning tree's to say, which is not recomputed.
                let columns: &[&str] = if add { if exists { &["allowed_vlans", "active_vlans"] } else { &["allowed_vlans"] } } else { &["allowed_vlans", "active_vlans", "forwarding_vlans"] };
                for c in columns {
                    let Some(mut set) = row.get(c).and_then(vlan_list) else { continue };
                    if add {
                        set.insert(*vlan);
                    } else {
                        set.remove(vlan);
                    }
                    row.columns.insert(c.to_string(), vlan_text(&set));
                }
            }
        }
        Edit::StaticRouteAdd { vrf, prefix, next_hop, interface, distance } => {
            let Some(net) = net_of(prefix, None) else { return done };
            done.found = true;
            let ad = u32::from(distance.unwrap_or(1));
            let best = tables.get("route").into_iter().flatten().filter(|r| route_is(r.row(), vrf, net)).map(|r| distance_of(r.row())).min();
            if best.is_some_and(|b| b < ad) {
                done.note = Some("Not installed: a collected route to the same prefix has a lower distance, so this one only floats behind it.".into());
                return done;
            }
            let mut columns = BTreeMap::from([("prefix".to_string(), net.0.to_string()), ("mask".to_string(), net.1.to_string()), ("proto".to_string(), "S".to_string())]);
            if let Some(h) = next_hop {
                columns.insert("next_hop".into(), h.clone());
            }
            if let Some(i) = interface {
                columns.insert("interface".into(), i.clone());
            }
            if !vrf.is_empty() {
                columns.insert("vrf".into(), vrf.clone());
            }
            columns.insert("ad".into(), ad.to_string());
            let row = Row { command: format!("{PROPOSED}{line}"), columns, extra: Default::default(), at: None };
            let mut into: Vec<&str> = ["route", "fib"].into_iter().filter(|t| tables.get(*t).is_some_and(|rows| !rows.is_empty())).collect();
            if into.is_empty() {
                into.push("route");
            }
            for table in into {
                let rows = tables.entry(table.to_string()).or_default();
                // The route with the lower distance is the one installed.
                rows.retain(|r| {
                    let goes = route_is(r.row(), vrf, net) && !(table == "route" && proto_word(r.row().get("proto").unwrap_or("")) == "static");
                    if goes {
                        done.removed.push((table.to_string(), r.row().clone()));
                    }
                    !goes
                });
                rows.push(proposed(row.clone()));
            }
        }
        Edit::StaticRouteRemove { vrf, prefix, next_hop, interface } => {
            let Some(net) = net_of(prefix, None) else { return done };
            let through = |r: &Row| match (next_hop, interface) {
                (Some(h), _) => r.list("next_hop").iter().any(|x| x == h),
                (None, Some(i)) => on_port(r, "interface", i),
                (None, None) => true,
            };
            let removable = |r: &Row, table: &str| route_is(r, vrf, net) && through(r) && (table == "fib" || proto_word(r.get("proto").unwrap_or("")) == "static");
            let in_route = tables.get("route").into_iter().flatten().any(|r| removable(r.row(), "route"));
            let route_collected = tables.get("route").is_some_and(|r| !r.is_empty());
            if route_collected && !in_route {
                return done;
            }
            for table in ["route", "fib"] {
                if let Some(rows) = tables.get_mut(table) {
                    rows.retain(|r| {
                        let goes = removable(r.row(), table);
                        if goes {
                            done.found = true;
                            done.removed.push((table.to_string(), r.row().clone()));
                        }
                        !goes
                    });
                }
            }
        }
        Edit::Unknown { .. } => {}
    }
    done
}

/// Why an edit that is modelled could not be applied to this run.
fn not_found(edit: &Edit, device: &str) -> String {
    match edit {
        Edit::InterfaceShutdown { interface } => format!("The run holds no interface {interface} on {device}."),
        Edit::TrunkVlanAdd { interface, .. } | Edit::TrunkVlanRemove { interface, .. } => format!("The run holds no trunk {interface} on {device}."),
        Edit::StaticRouteRemove { prefix, .. } => format!("The run holds no static route to {prefix} on {device} through what the line names."),
        Edit::StaticRouteAdd { prefix, .. } => format!("{prefix} is not a prefix the model can hold."),
        Edit::Unknown { reason } => reason.clone(),
    }
}

/// The run and its devices' rows with `lines` applied on `device`, each
/// line's edits as applied, and the routes it added or removed there.
pub fn apply(inputs: &[DeviceIn], run: &Run, device: &str, lines: &[ProposedLine]) -> (Vec<DeviceIn>, Run, Vec<LineEdit>, Vec<RouteChange>) {
    let graph = corelens_topology::build(inputs);
    let key = name_key(device);
    let ids: Vec<String> = graph.nodes.iter().find(|n| name_key(&n.name) == key).map(|n| n.device_ids.clone()).unwrap_or_default();
    let mut inputs = inputs.to_vec();
    let mut run = run.clone();
    let name = run.device(device).map(|d| d.name.clone()).unwrap_or_else(|| device.trim().to_string());
    let at = run.devices.iter().position(|d| name_key(&d.name) == key);
    let mut out = Vec::new();
    let mut routes: Vec<RouteChange> = Vec::new();
    for l in lines {
        let mut edits = edits_of(l);
        let mut note = None;
        for e in edits.iter_mut() {
            if matches!(e, Edit::Unknown { .. }) {
                continue;
            }
            let cite = Cite { device: name.clone(), command: format!("{PROPOSED}{}", l.line), ran_at: 0 };
            let mut found = false;
            let mut silenced: Vec<IpAddr> = Vec::new();
            for d in inputs.iter_mut().filter(|d| ids.contains(&d.device_id)) {
                let done = apply_edit(&mut d.tables, e, &l.line, &|r| r);
                found |= done.found;
                silenced.extend(done.silenced);
            }
            if let Some(i) = at {
                let old: Vec<CitedRow> = run.devices[i].tables.values().flatten().cloned().collect();
                let done = apply_edit(&mut run.devices[i].tables, e, &l.line, &|row| CitedRow { row, cite: cite.clone() });
                found &= done.found;
                note = note.or(done.note.clone());
                // Each routing table's change once: the routing table's
                // where it was collected, else the forwarding table's.
                let table = if run.devices[i].tables.get("route").is_some_and(|r| !r.is_empty()) { "route" } else { "fib" };
                if matches!(e, Edit::StaticRouteAdd { .. } | Edit::StaticRouteRemove { .. }) {
                    for (_, row) in done.removed.iter().filter(|(t, _)| t == table) {
                        let cites = old.iter().find(|c| &c.row == row).map(|c| vec![c.cite.clone()]).unwrap_or_default();
                        routes.push(RouteChange { device: name.clone(), vrf: vrf_of(row), prefix: prefix_text(row), change: RouteMove::Removed, line: l.line.clone(), cites });
                    }
                    if let (Edit::StaticRouteAdd { vrf, prefix, .. }, true) = (&*e, done.found && done.note.is_none()) {
                        routes.push(RouteChange { device: name.clone(), vrf: vrf.clone(), prefix: prefix.clone(), change: RouteMove::Added, line: l.line.clone(), cites: vec![cite.clone()] });
                    }
                }
            } else {
                found = false;
            }
            if !found {
                *e = Edit::Unknown { reason: not_found(e, &name) };
            } else if !silenced.is_empty() {
                // Another device's ARP entry for an address that no longer
                // answers would age out.
                let answers = |r: &Row| !r.get("ip").and_then(|a| a.trim().parse::<IpAddr>().ok()).is_some_and(|a| silenced.contains(&a));
                for d in inputs.iter_mut() {
                    if let Some(rows) = d.tables.get_mut("arp") {
                        rows.retain(answers);
                    }
                }
                for d in run.devices.iter_mut() {
                    if let Some(rows) = d.tables.get_mut("arp") {
                        rows.retain(|r| answers(&r.row));
                    }
                }
            }
        }
        let modelled = !edits.is_empty() && edits.iter().all(|e| !matches!(e, Edit::Unknown { .. }));
        out.push(LineEdit { block: l.block.clone(), line: l.line.clone(), edits, modelled, note });
    }
    (inputs, run, out, routes)
}

fn prefix_text(r: &Row) -> String {
    match r.get("prefix").and_then(|p| net_of(p, r.get("mask"))) {
        Some((a, len)) => format!("{a}/{len}"),
        None => r.get("prefix").unwrap_or("").to_string(),
    }
}

/// A flow judged as the failure sweep judges it, but for one delivered
/// before that after the change only loops or is dropped on every path:
/// the collected routes leave it no way, which is what the change does
/// to it, and a routing protocol may still find one.
fn judge(f: &crate::paths::FlowImpact) -> FlowVerdict {
    let delivered = |e: &Ending| matches!(e, Ending::Delivered { .. });
    let before = !f.before.is_empty() && f.before.iter().any(|p| delivered(&p.ending));
    let nowhere = !f.after.is_empty() && f.after.iter().all(|p| matches!(p.ending, Ending::Dropped { .. } | Ending::Loop { .. }));
    if before && nowhere {
        return FlowVerdict::NoPathInCollectedRoutes;
    }
    sweep::judge(f)
}

/// `lines` applied on `device` to the run's model, and the flows of
/// interest traced before and after.
///
/// `inputs` are the run's devices as the topology and path builders read
/// them, and `run` the same rows with their cites. The model as collected
/// is built from `inputs`, and the model with the change from `inputs`
/// edited; a built model is never edited.
pub fn change(inputs: &[DeviceIn], run: &Run, device: &str, lines: &[ProposedLine], flows: &[Flow]) -> ChangeSweep {
    let before = Net::build(inputs, &corelens_topology::build(inputs));
    let (edited, after_run, edits, routes) = apply(inputs, run, device, lines);
    let after = Net::build(&edited, &corelens_topology::build(&edited));
    let name = before.find_box(device).map(|b| before.boxes[b].name.clone()).unwrap_or_else(|| device.trim().to_string());
    let mut down = Down::default();
    let mut vlans_off = Vec::new();
    for e in edits.iter().filter(|l| l.modelled).flat_map(|l| &l.edits) {
        match e {
            Edit::InterfaceShutdown { interface } => down.links.push(DownLink { device: name.clone(), interface: interface.clone() }),
            Edit::TrunkVlanRemove { interface, vlan } => vlans_off.push(VlanOff { device: name.clone(), interface: interface.clone(), vlan: vlan.to_string() }),
            _ => {}
        }
    }
    let modelled = edits.iter().filter(|l| l.modelled).count();
    let n = edits.len();
    // What the change takes down loses its way as a failure of it would.
    let prefixes = if down.links.is_empty() { Vec::new() } else { sweep::sweep(&before, run, &down, &[]).prefixes };
    let flows = retrace_models((&before, run), (&after, &after_run), &down, &vlans_off, flows)
        .into_iter()
        .map(|impact| {
            let result = match judge(&impact) {
                FlowVerdict::Unchanged if modelled < n => FlowVerdict::Unjudged { reason: format!("{} A line not modelled may change it.", summary(modelled, n)) },
                v => v,
            };
            FlowSweep { result, impact }
        })
        .collect();
    let mut limits: Vec<String> = sweep::LIMITS.iter().map(|l| l.to_string()).collect();
    limits.push(CHANGE_LIMIT.to_string());
    ChangeSweep { limits, device: name, modelled, lines: n, summary: summary(modelled, n), edits, down, routes, prefixes, flows }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(object: Object, change: Change) -> Touched {
        Touched { device: "R1".into(), object, change }
    }

    fn line(text: &str, touched: Vec<Touched>) -> ProposedLine {
        ProposedLine { block: None, line: text.into(), touched, unread: None }
    }

    fn row(command: &str, columns: &[(&str, &str)]) -> Row {
        Row { command: command.into(), columns: columns.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), extra: Default::default(), at: None }
    }

    #[test]
    fn each_line_kind_becomes_its_edit_and_anything_else_is_unknown() {
        let shut = line("shutdown", vec![t(Object::Interface { name: "Vlan30".into() }, Change::Down)]);
        assert_eq!(edits_of(&shut), vec![Edit::InterfaceShutdown { interface: "Vlan30".into() }]);
        let trunk = line("switchport trunk allowed vlan 10,20,99", vec![t(Object::TrunkVlan { interface: "Port-channel13".into(), vlan: 30 }, Change::Removed)]);
        assert_eq!(edits_of(&trunk), vec![Edit::TrunkVlanRemove { interface: "Port-channel13".into(), vlan: 30 }]);
        let route = line("ip route vrf A 10.9.0.0 255.255.0.0 Vlan30 10.30.0.5 200 name lab", vec![t(Object::Route { vrf: "A".into(), prefix: "10.9.0.0".into(), mask: 16 }, Change::Changed)]);
        assert_eq!(edits_of(&route), vec![Edit::StaticRouteAdd { vrf: "A".into(), prefix: "10.9.0.0/16".into(), next_hop: Some("10.30.0.5".into()), interface: Some("Vlan30".into()), distance: Some(200) }]);
        let gone = line("ip route 0.0.0.0 0.0.0.0 10.0.1.2", vec![t(Object::Route { vrf: String::new(), prefix: "0.0.0.0".into(), mask: 0 }, Change::Removed)]);
        assert_eq!(edits_of(&gone), vec![Edit::StaticRouteRemove { vrf: String::new(), prefix: "0.0.0.0/0".into(), next_hop: Some("10.0.1.2".into()), interface: None }]);
        let bgp = line("router bgp 65000", vec![t(Object::RoutingProcess { proto: "bgp".into(), id: Some("65000".into()) }, Change::Changed)]);
        assert!(matches!(&edits_of(&bgp)[..], [Edit::Unknown { reason }] if reason.contains("not recomputed")));
        assert!(matches!(&edits_of(&line("banner motd x", vec![]))[..], [Edit::Unknown { .. }]));
        let desc = line("description spare", vec![t(Object::Interface { name: "Gi1/0/1".into() }, Change::Changed)]);
        assert!(matches!(&edits_of(&desc)[..], [Edit::Unknown { .. }]));
    }

    #[test]
    fn the_mapping_s_entries_are_one_line_each() {
        let a = t(Object::TrunkVlan { interface: "Po13".into(), vlan: 30 }, Change::Removed);
        let b = t(Object::TrunkVlan { interface: "Po13".into(), vlan: 40 }, Change::Removed);
        let block = Some("interface Port-channel13".to_string());
        let lines = lines_of([(block.clone(), "switchport trunk allowed vlan 10".to_string(), Some(a.clone())), (block.clone(), "switchport trunk allowed vlan 10".to_string(), Some(b.clone())), (None, "router bgp 1".to_string(), None)]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].touched, vec![a, b]);
        assert!(lines[1].touched.is_empty());
    }

    #[test]
    fn the_summary_never_hides_what_was_not_modelled() {
        assert_eq!(summary(0, 1), "0 of 1 line modelled; the rest not shown.");
        assert_eq!(summary(2, 3), "2 of 3 lines modelled; the rest not shown.");
        assert_eq!(summary(2, 2), "2 of 2 lines modelled.");
    }

    #[test]
    fn vlan_lists_are_written_back_as_devices_write_them() {
        assert_eq!(vlan_text(&[10, 20, 30, 31, 32, 99].into_iter().collect()), "10,20,30-32,99");
        assert_eq!(vlan_text(&BTreeSet::new()), "none");
    }

    #[test]
    fn a_shut_interface_loses_its_attached_routes_arp_macs_and_groups_and_keeps_the_rest() {
        let mut tables: Tables<Row> = BTreeMap::new();
        tables.insert("interface".into(), vec![row("i", &[("name", "Vl30"), ("admin", "up"), ("oper", "up")]), row("i", &[("name", "Vl20"), ("admin", "up")])]);
        tables.insert("route".into(), vec![row("r", &[("prefix", "10.30.0.0"), ("mask", "24"), ("proto", "C"), ("interface", "Vlan30")]), row("r", &[("prefix", "10.30.0.2"), ("mask", "32"), ("proto", "L"), ("interface", "Vlan30")]), row("r", &[("prefix", "10.0.0.0"), ("mask", "8"), ("proto", "O"), ("interface", "Vlan30"), ("next_hop", "10.30.0.3")])]);
        tables.insert("arp".into(), vec![row("a", &[("ip", "10.30.0.21"), ("interface", "Vlan30")]), row("a", &[("ip", "10.20.0.21"), ("interface", "Vlan20")])]);
        tables.insert("fhrp".into(), vec![row("f", &[("interface", "Vl30"), ("vip", "10.30.0.1")])]);
        let done = apply_edit(&mut tables, &Edit::InterfaceShutdown { interface: "Vlan30".into() }, "shutdown", &|r| r);
        assert!(done.found);
        assert_eq!(tables["interface"][0].get("admin"), Some("administratively down"));
        assert_eq!(tables["interface"][1].get("admin"), Some("up"));
        // A route learned over the port stays: routes are not withdrawn.
        assert_eq!(tables["route"].len(), 1);
        assert_eq!(done.removed.len(), 2);
        assert_eq!(tables["arp"].len(), 1);
        assert!(tables["fhrp"].is_empty());
    }

    #[test]
    fn a_static_route_is_added_cited_as_proposed_and_removed_only_where_it_is() {
        let mut tables: Tables<Row> = BTreeMap::new();
        tables.insert("route".into(), vec![row("r", &[("prefix", "10.9.0.0"), ("mask", "16"), ("proto", "O"), ("next_hop", "10.0.1.2")])]);
        let add = Edit::StaticRouteAdd { vrf: String::new(), prefix: "10.9.0.0/16".into(), next_hop: Some("10.0.1.6".into()), interface: None, distance: None };
        let done = apply_edit(&mut tables, &add, "ip route 10.9.0.0 255.255.0.0 10.0.1.6", &|r| r);
        assert!(done.found && done.note.is_none());
        let rows = &tables["route"];
        assert_eq!(rows.len(), 1, "the OSPF route leaves the table for the static one");
        assert_eq!(rows[0].command, "proposed, not collected: ip route 10.9.0.0 255.255.0.0 10.0.1.6");
        assert_eq!(rows[0].get("next_hop"), Some("10.0.1.6"));
        // A floating static stays out.
        let mut t2: Tables<Row> = BTreeMap::new();
        t2.insert("route".into(), vec![row("r", &[("prefix", "10.9.0.0"), ("mask", "16"), ("proto", "O")])]);
        let floating = Edit::StaticRouteAdd { vrf: String::new(), prefix: "10.9.0.0/16".into(), next_hop: Some("10.0.1.6".into()), interface: None, distance: Some(250) };
        let done = apply_edit(&mut t2, &floating, "ip route 10.9.0.0 255.255.0.0 10.0.1.6 250", &|r| r);
        assert!(done.note.is_some() && t2["route"].len() == 1 && t2["route"][0].command == "r");
        // Removed through another next hop: not there.
        let remove = Edit::StaticRouteRemove { vrf: String::new(), prefix: "10.9.0.0/16".into(), next_hop: Some("10.0.1.9".into()), interface: None };
        assert!(!apply_edit(&mut tables, &remove, "ip route 10.9.0.0 255.255.0.0 10.0.1.9", &|r| r).found);
        let remove = Edit::StaticRouteRemove { vrf: String::new(), prefix: "10.9.0.0/16".into(), next_hop: Some("10.0.1.6".into()), interface: None };
        assert!(apply_edit(&mut tables, &remove, "ip route 10.9.0.0 255.255.0.0 10.0.1.6", &|r| r).found);
        assert!(tables["route"].is_empty());
    }
}
