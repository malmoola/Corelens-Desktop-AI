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
//!   route added with the distance of the static routes installed joins
//!   them, with a lower one takes the place of the routes it beats, and
//!   with a higher one only floats behind them; where only the forwarding
//!   table holds the prefix, which does not say its distance, it is not
//!   modelled. A route added is cited as proposed, not collected.
//! - **An access-list entry added or removed** on a firewall whose access
//!   lists are its policy (Cisco ASA) adds or removes the rule in its policy
//!   table, at the line the device would put it, and the rules after it are
//!   numbered again. An entry added is the row the device's own reader
//!   would read it as, cited as proposed. A router's or switch's access
//!   list is not in the path model and is not modelled.
//! - **A policy bound or unbound** (`access-group`) adds or removes the
//!   binding, one list per interface and direction.
//! - **A NAT rule added or removed** (ASA twice NAT and object NAT) adds or
//!   removes the rule in its NAT table, in the section ASA reads it in,
//!   and in object NAT in ASA's order: static before dynamic, the fewest
//!   real addresses first. Two rules that differ only by their service are
//!   two rules.
//!
//! Every other line is [`Edit::Unknown`] with the reason, and the result
//! says how many of the lines were modelled. A result never says a flow
//! is still delivered, by the same way or another, while any line was not
//! modelled: a flow it would call unchanged, rerouted, narrowed, translated
//! otherwise or now allowed is not judged.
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
    /// An access-list entry the line adds, read as the device's own reader
    /// reads the reply that prints it: the columns of its policy table's
    /// row. Without it an entry added is not modelled.
    pub read: Option<BTreeMap<String, String>>,
}

/// The mapping's entries as lines: one per block and line, in the order
/// they come, with every object each touches. `None` is a line whose
/// object could not be said.
pub fn lines_of(
    mapped: impl IntoIterator<Item = (Option<String>, String, Option<Touched>)>,
) -> Vec<ProposedLine> {
    let mut out: Vec<ProposedLine> = Vec::new();
    for (block, line, touched) in mapped {
        let i = match out.iter().position(|l| l.block == block && l.line == line) {
            Some(i) => i,
            None => {
                out.push(ProposedLine {
                    block,
                    line,
                    ..ProposedLine::default()
                });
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
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Edit {
    /// The interface is shut down.
    InterfaceShutdown { interface: String },
    /// The VLAN is added to the trunk's allowed list.
    TrunkVlanAdd { interface: String, vlan: u16 },
    /// The VLAN is removed from the trunk's allowed list.
    TrunkVlanRemove { interface: String, vlan: u16 },
    /// A static route is added. `vrf` is empty for the global table.
    StaticRouteAdd {
        vrf: String,
        prefix: String,
        next_hop: Option<String>,
        interface: Option<String>,
        distance: Option<u8>,
    },
    /// A static route is removed: the one through `next_hop` or out of
    /// `interface`, where the line names one.
    StaticRouteRemove {
        vrf: String,
        prefix: String,
        next_hop: Option<String>,
        interface: Option<String>,
    },
    /// An entry is added to an access list, at line `at` as the device
    /// numbers the list (its remarks counted), or at its end. On a
    /// firewall whose access lists are its policy, a rule of it.
    AclEntryAdd {
        acl: String,
        at: Option<u32>,
        entry: String,
        /// The entry as its policy table's row would hold it.
        #[serde(skip)]
        read: BTreeMap<String, String>,
    },
    /// An entry is removed from an access list.
    AclEntryRemove { acl: String, entry: String },
    /// A remark is added to or removed from an access list: no traffic
    /// changes, but one added at a line moves the lines after it.
    AclRemark {
        acl: String,
        at: Option<u32>,
        removed: bool,
    },
    /// A policy (an access list) is bound to an interface in a direction,
    /// or globally where `interface` is `None`.
    PolicyBind {
        policy: String,
        interface: Option<String>,
        direction: String,
    },
    /// A policy's binding is removed.
    PolicyUnbind {
        policy: String,
        interface: Option<String>,
        direction: String,
    },
    /// A NAT rule is added.
    NatRuleAdd { rule: AsaNat },
    /// A NAT rule is removed.
    NatRuleRemove { rule: AsaNat },
    /// Not modelled, and why.
    Unknown { reason: String },
}

/// An ASA NAT rule as it is typed: twice NAT (`nat (inside,outside) source
/// static A B destination static C D`) or object NAT (`nat (dmz,outside)
/// static 198.51.100.12` inside `object network A`, whose object is the
/// real source).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AsaNat {
    /// The interface the real addresses are behind, and the mapped one.
    pub real_if: String,
    pub mapped_if: String,
    /// `static` or `dynamic`.
    pub kind: String,
    pub source_real: String,
    pub source_mapped: String,
    /// Twice NAT's destination as Cisco writes it: the address the packet
    /// arrives with, then the one it leaves with.
    pub destination: Option<(String, String)>,
    /// The service words as written (`tcp www 8080`), where there are any.
    pub service: Option<String>,
    /// The section ASA reads it in: 1 manual (twice) NAT, 2 object NAT,
    /// 3 manual NAT placed `after-auto`.
    pub section: u8,
    /// `line N` within section 1.
    pub at: Option<u32>,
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
        return vec![Edit::Unknown {
            reason: line
                .unread
                .clone()
                .unwrap_or_else(|| "The line names nothing the model holds.".into()),
        }];
    }
    line.touched.iter().flat_map(|t| edit_of(t, line)).collect()
}

fn unknown(reason: &str) -> Vec<Edit> {
    vec![Edit::Unknown {
        reason: reason.to_string(),
    }]
}

fn edit_of(t: &Touched, proposed: &ProposedLine) -> Vec<Edit> {
    let line = proposed.line.as_str();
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
        (Object::Acl { .. }, _) => unknown("A router's or switch's access list is not in the path model: only a firewall's policy is."),
        (Object::Policy { name }, change) => policy_edit(name, proposed, change),
        (Object::NatRule { .. }, change) => match asa_nat(proposed.block.as_deref(), line) {
            Some(rule) => vec![if change == Change::Removed { Edit::NatRuleRemove { rule } } else { Edit::NatRuleAdd { rule } }],
            _ => unknown("The NAT rule could not be read from the line."),
        },
        (Object::FhrpGroup { .. }, _) => unknown("An FHRP group's settings are not modelled."),
        (Object::Lag { .. }, _) => unknown("A bundle's membership is not modelled."),
        // The device's SSH server and keys change no forwarding.
        (Object::ManagementPlane, _) => Vec::new(),
        (Object::Vrf { .. }, _) => unknown("An interface moved into or out of a VRF, or a VRF's definition, is not modelled."),
    }
}

/// The words of a line with a leading `no` taken off, and whether it was there.
fn negated(line: &str) -> (bool, Vec<&str>) {
    let w: Vec<&str> = line.split_whitespace().collect();
    match w.first() {
        Some(f) if f.eq_ignore_ascii_case("no") => (true, w[1..].to_vec()),
        _ => (false, w),
    }
}

/// An access-list or access-group line of a firewall whose access lists
/// are its policy, as the edit it makes to that policy.
fn policy_edit(name: &str, proposed: &ProposedLine, change: Change) -> Vec<Edit> {
    let (no, w) = negated(&proposed.line);
    let removed = no || change == Change::Removed;
    let lower: Vec<String> = w.iter().map(|x| x.to_ascii_lowercase()).collect();
    let word = |i: usize| lower.get(i).map(String::as_str).unwrap_or("");
    match word(0) {
        "access-list" if w.len() > 2 => {
            let acl = w[1].to_string();
            let (at, rest) = if word(2) == "line" {
                (
                    w.get(3).and_then(|n| n.parse::<u32>().ok()),
                    &w[4.min(w.len())..],
                )
            } else {
                (None, &w[2..])
            };
            if word(2) == "line" && at.is_none() {
                return unknown("The access-list line's number could not be read.");
            }
            match rest.first().map(|x| x.to_ascii_lowercase()).as_deref() {
                Some("remark") => vec![Edit::AclRemark { acl, at, removed }],
                Some("extended" | "standard") => {
                    let entry = format!("access-list {acl} {}", rest.join(" "));
                    if removed {
                        vec![Edit::AclEntryRemove { acl, entry }]
                    } else {
                        vec![Edit::AclEntryAdd { acl, at, entry, read: proposed.read.clone().unwrap_or_default() }]
                    }
                }
                _ => unknown("Only an access list's extended and standard entries are traffic the path model follows."),
            }
        }
        "access-group" if w.len() > 2 => {
            let policy = w[1].to_string();
            let (interface, direction) = match (word(2), word(3)) {
                ("global", _) => (None, "global".to_string()),
                (d @ ("in" | "out"), "interface") if w.len() > 4 => {
                    (Some(w[4].to_string()), d.to_string())
                }
                _ => {
                    return unknown(
                        "The access-group line's interface and direction could not be read.",
                    )
                }
            };
            vec![if removed {
                Edit::PolicyUnbind {
                    policy,
                    interface,
                    direction,
                }
            } else {
                Edit::PolicyBind {
                    policy,
                    interface,
                    direction,
                }
            }]
        }
        _ => unknown(&format!(
            "The line changes {name} in a way the model does not represent."
        )),
    }
}

/// An ASA NAT line, `no` aside: twice NAT at the top level, or object NAT
/// inside `object network <name>`.
pub fn asa_nat(block: Option<&str>, line: &str) -> Option<AsaNat> {
    let (_, w) = negated(line);
    if !w.first()?.eq_ignore_ascii_case("nat") {
        return None;
    }
    let (real_if, mapped_if) = w
        .get(1)?
        .strip_prefix('(')?
        .strip_suffix(')')?
        .split_once(',')?;
    let object = block.and_then(|b| {
        let bw: Vec<&str> = b.split_whitespace().collect();
        (bw.len() == 3
            && bw[0].eq_ignore_ascii_case("object")
            && bw[1].eq_ignore_ascii_case("network"))
        .then(|| bw[2].to_string())
    });
    let mut i = 2;
    let mut at = None;
    let mut section = 1;
    // A mapped address may be two words: `pat-pool <name>`, `interface ipv6`.
    let take = |i: &mut usize| -> Option<String> {
        let first = w.get(*i)?.to_string();
        *i += 1;
        if first.eq_ignore_ascii_case("pat-pool")
            || (first.eq_ignore_ascii_case("interface")
                && w.get(*i).is_some_and(|x| x.eq_ignore_ascii_case("ipv6")))
        {
            let second = w.get(*i)?;
            *i += 1;
            return Some(format!("{first} {second}"));
        }
        Some(first)
    };
    let (kind, source_real, source_mapped) = match object {
        Some(name) => {
            section = 2;
            let kind = w.get(i)?.to_ascii_lowercase();
            i += 1;
            (kind, name, take(&mut i)?)
        }
        None => {
            match w.get(i).map(|x| x.to_ascii_lowercase()).as_deref() {
                Some("line") => {
                    at = Some(w.get(i + 1)?.parse().ok()?);
                    i += 2;
                }
                Some("after-auto") => {
                    section = 3;
                    i += 1;
                }
                _ => {}
            }
            if !w.get(i)?.eq_ignore_ascii_case("source") {
                return None;
            }
            let kind = w.get(i + 1)?.to_ascii_lowercase();
            i += 2;
            let real = take(&mut i)?;
            (kind, real, take(&mut i)?)
        }
    };
    if !matches!(kind.as_str(), "static" | "dynamic") {
        return None;
    }
    let mut destination = None;
    let mut service = None;
    while i < w.len() {
        match w[i].to_ascii_lowercase().as_str() {
            "destination"
                if w.get(i + 1)
                    .is_some_and(|x| x.eq_ignore_ascii_case("static")) =>
            {
                i += 2;
                let a = take(&mut i)?;
                destination = Some((a, w.get(i)?.to_string()));
                i += 1;
            }
            "service" => {
                let words: Vec<&str> = w[i + 1..]
                    .iter()
                    .take_while(|x| {
                        !matches!(
                            x.to_ascii_lowercase().as_str(),
                            "dns"
                                | "no-proxy-arp"
                                | "route-lookup"
                                | "unidirectional"
                                | "inactive"
                                | "description"
                                | "net-to-net"
                                | "extended"
                                | "flat"
                        )
                    })
                    .copied()
                    .collect();
                i += 1 + words.len();
                service = Some(words.join(" "));
            }
            // An inactive rule translates nothing.
            "inactive" => return None,
            _ => i += 1,
        }
    }
    Some(AsaNat {
        real_if: real_if.to_string(),
        mapped_if: mapped_if.to_string(),
        kind,
        source_real,
        source_mapped,
        destination,
        service,
        section,
        at,
    })
}

/// An ASA's lines as typed, one entry each, with what each touches: an
/// access-list entry or remark, or an access-group, touches that list as
/// the firewall's policy; a NAT rule, at the top level or inside `object
/// network`, touches the NAT table. Every other line touches nothing the
/// model holds and says so. `read` reads an entry the line adds as the
/// device's own reader reads the reply that prints it.
pub fn asa_lines(
    device: &str,
    typed: &[String],
    read: &dyn Fn(&str) -> Option<BTreeMap<String, String>>,
) -> Vec<ProposedLine> {
    const OTHER: &str = "On an ASA the model holds access-list entries, access-group bindings and NAT rules; this line is none of them.";
    let mut out = Vec::new();
    let mut block: Option<String> = None;
    let touched = |object: Object, no: bool| Touched {
        device: device.to_string(),
        object,
        change: if no { Change::Removed } else { Change::Changed },
    };
    for raw in typed {
        let indented = raw.starts_with([' ', '\t']);
        let line = raw.trim();
        let lower = line.to_ascii_lowercase();
        if line.is_empty() || line == "!" {
            continue;
        }
        if lower == "exit" || lower == "end" {
            block = None;
            continue;
        }
        if !indented {
            block = None;
            if ["object network ", "object service ", "object-group "]
                .iter()
                .any(|p| lower.starts_with(p))
            {
                // Opening an object is framing; what is typed inside it is a line.
                block = Some(line.to_string());
                continue;
            }
        }
        let (no, w) = negated(line);
        let first = w
            .first()
            .map(|x| x.to_ascii_lowercase())
            .unwrap_or_default();
        let mut l = ProposedLine {
            block: block.clone(),
            line: line.to_string(),
            ..ProposedLine::default()
        };
        match (block.as_deref(), first.as_str()) {
            (Some(b), "nat") if b.to_ascii_lowercase().starts_with("object network ") => {
                let name = b.split_whitespace().nth(2).unwrap_or("").to_string();
                l.touched.push(touched(Object::NatRule { seq: name }, no));
            }
            (Some(_), _) => l.unread = Some("An object's definition is not modelled.".into()),
            (None, "nat") => l
                .touched
                .push(touched(Object::NatRule { seq: String::new() }, no)),
            (None, "access-list" | "access-group") if w.len() > 2 => {
                l.touched.push(touched(
                    Object::Policy {
                        name: w[1].to_string(),
                    },
                    no,
                ));
                if first == "access-list" && !no {
                    let rest = if w[2].eq_ignore_ascii_case("line") {
                        &w[4.min(w.len())..]
                    } else {
                        &w[2..]
                    };
                    l.read = read(&format!("access-list {} {}", w[1], rest.join(" ")));
                }
            }
            _ => l.unread = Some(OTHER.into()),
        }
        out.push(l);
    }
    out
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
    let keyword = |x: &str| {
        [
            "name",
            "tag",
            "permanent",
            "track",
            "global",
            "multicast",
            "dhcp",
        ]
        .contains(&x.to_ascii_lowercase().as_str())
    };
    if let Some(x) = w.get(i).filter(|x| {
        x.starts_with(|c: char| c.is_ascii_alphabetic())
            && !keyword(x)
            && x.parse::<IpAddr>().is_err()
    }) {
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
    /// Why the edit could not be applied, where it is more than that its
    /// object is not there.
    refused: Option<String>,
}

fn same_port(a: &str, b: &str) -> bool {
    port_key(a) == port_key(b)
}

/// The rows of `table` whose `column` names the port.
fn on_port(r: &Row, column: &str, port: &str) -> bool {
    r.get(column).is_some_and(|p| {
        p.split([',', ' '])
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .any(|p| same_port(p, port))
    })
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
        out.push(if z > a {
            format!("{a}-{z}")
        } else {
            a.to_string()
        });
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
    let given = r
        .get("ad")
        .or_else(|| r.extra.get("distance").and_then(|v| v.as_str()))
        .and_then(|v| v.trim().parse().ok());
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
fn apply_edit<R: RowOf + Clone>(
    tables: &mut Tables<R>,
    edit: &Edit,
    line: &str,
    proposed: &dyn Fn(Row) -> R,
) -> Done {
    let mut done = Done::default();
    match edit {
        Edit::InterfaceShutdown { interface } => {
            for r in tables.get_mut("interface").into_iter().flatten() {
                let row = r.row_mut();
                if row.get("name").is_some_and(|n| same_port(n, interface)) {
                    done.found = true;
                    row.columns
                        .insert("admin".into(), "administratively down".into());
                    row.columns.insert("oper".into(), "down".into());
                }
            }
            if let Some(rows) = tables.get_mut("ip_address") {
                rows.retain(|r| {
                    let goes = on_port(r.row(), "interface", interface);
                    if goes {
                        done.found = true;
                        done.silenced.extend(
                            r.row()
                                .get("ip")
                                .and_then(|a| split_prefix(a, None).0.parse::<IpAddr>().ok()),
                        );
                    }
                    !goes
                });
            }
            for table in ["route", "fib"] {
                if let Some(rows) = tables.get_mut(table) {
                    rows.retain(|r| {
                        let row = r.row();
                        let ifaces = row.list("interface");
                        let attached = matches!(
                            proto_word(row.get("proto").unwrap_or("")).as_str(),
                            "connected" | "local"
                        );
                        let goes = attached
                            && !ifaces.is_empty()
                            && ifaces.iter().all(|i| same_port(i, interface));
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
            let exists = tables
                .get("vlan")
                .into_iter()
                .flatten()
                .any(|r| r.row().get("vlan_id").and_then(vlan_of) == Some(*vlan));
            for r in tables.get_mut("trunk").into_iter().flatten() {
                let row = r.row_mut();
                if !row
                    .get("interface")
                    .is_some_and(|n| same_port(n, interface))
                {
                    continue;
                }
                done.found = true;
                // The forwarding list is spanning tree's to say, which is not recomputed.
                let columns: &[&str] = if add {
                    if exists {
                        &["allowed_vlans", "active_vlans"]
                    } else {
                        &["allowed_vlans"]
                    }
                } else {
                    &["allowed_vlans", "active_vlans", "forwarding_vlans"]
                };
                for c in columns {
                    let Some(mut set) = row.get(c).and_then(vlan_list) else {
                        continue;
                    };
                    if add {
                        set.insert(*vlan);
                    } else {
                        set.remove(vlan);
                    }
                    row.columns.insert(c.to_string(), vlan_text(&set));
                }
            }
        }
        Edit::StaticRouteAdd {
            vrf,
            prefix,
            next_hop,
            interface,
            distance,
        } => {
            let Some(net) = net_of(prefix, None) else {
                return done;
            };
            let ad = u32::from(distance.unwrap_or(1));
            let is_static = |r: &Row| proto_word(r.get("proto").unwrap_or("")) == "static";
            let held: Vec<&Row> = tables
                .get("route")
                .into_iter()
                .flatten()
                .map(RowOf::row)
                .filter(|r| route_is(r, vrf, net))
                .collect();
            let best = held.iter().map(|r| distance_of(r)).min();
            if best.is_some_and(|b| b < ad) {
                done.found = true;
                done.note = Some("Not installed: a collected route to the same prefix has a lower distance, so this one only floats behind it.".into());
                return done;
            }
            let route_collected = tables.get("route").is_some_and(|rows| !rows.is_empty());
            if !route_collected
                && tables
                    .get("fib")
                    .into_iter()
                    .flatten()
                    .any(|r| route_is(r.row(), vrf, net))
            {
                done.refused = Some(format!("The run holds {prefix} in the forwarding table only, which does not say the installed route's distance, so whether this route takes its place, joins it or floats behind it cannot be modelled."));
                return done;
            }
            // Of the same distance as the static routes installed, it joins
            // them and the device forwards over each; of a lower one, it
            // takes the place of every route it beats.
            let joins = best == Some(ad)
                && held
                    .iter()
                    .filter(|r| distance_of(r) == ad)
                    .all(|r| is_static(r));
            done.found = true;
            let mut columns = BTreeMap::from([
                ("prefix".to_string(), net.0.to_string()),
                ("mask".to_string(), net.1.to_string()),
                ("proto".to_string(), "S".to_string()),
            ]);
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
            let row = Row {
                command: format!("{PROPOSED}{line}"),
                columns,
                extra: Default::default(),
                at: None,
            };
            let mut into: Vec<&str> = ["route", "fib"]
                .into_iter()
                .filter(|t| tables.get(*t).is_some_and(|rows| !rows.is_empty()))
                .collect();
            if into.is_empty() {
                into.push("route");
            }
            for table in into {
                let rows = tables.entry(table.to_string()).or_default();
                rows.retain(|r| {
                    let goes = route_is(r.row(), vrf, net) && !joins;
                    if goes {
                        done.removed.push((table.to_string(), r.row().clone()));
                    }
                    !goes
                });
                rows.push(proposed(row.clone()));
            }
        }
        Edit::StaticRouteRemove {
            vrf,
            prefix,
            next_hop,
            interface,
        } => {
            let Some(net) = net_of(prefix, None) else {
                return done;
            };
            let through = |r: &Row| match (next_hop, interface) {
                (Some(h), _) => r.list("next_hop").iter().any(|x| x == h),
                (None, Some(i)) => on_port(r, "interface", i),
                (None, None) => true,
            };
            let removable = |r: &Row, table: &str| {
                route_is(r, vrf, net)
                    && through(r)
                    && (table == "fib" || proto_word(r.get("proto").unwrap_or("")) == "static")
            };
            let in_route = tables
                .get("route")
                .into_iter()
                .flatten()
                .any(|r| removable(r.row(), "route"));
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
        Edit::AclEntryAdd {
            acl,
            at,
            entry,
            read,
        } => {
            let Some(rows) = policy_rows(tables, &mut done) else {
                return done;
            };
            let list: Vec<usize> = (0..rows.len())
                .filter(|i| rows[*i].row().get("name") == Some(acl.as_str()))
                .collect();
            if list.iter().any(|i| same_entry(rows[*i].row(), entry)) {
                done.found = true;
                done.note = Some(format!("{acl} already holds this entry, and the device keeps it once: nothing changes."));
                return done;
            }
            if read.is_empty() {
                done.refused = Some(
                    "The entry could not be read as the firewall's policy table reads its entries."
                        .into(),
                );
                return done;
            }
            let last = list
                .iter()
                .filter_map(|i| seq_of(rows[*i].row()))
                .max()
                .unwrap_or(0);
            let n = match at {
                Some(n) if *n >= 1 && *n <= last => *n,
                _ => last + 1,
            };
            renumber(rows, acl, n, true);
            let place = list
                .iter()
                .copied()
                .find(|i| seq_of(rows[*i].row()).is_some_and(|s| s > n))
                .or_else(|| list.last().map(|i| i + 1))
                .unwrap_or(rows.len());
            let mut columns = read.clone();
            columns.insert("name".into(), acl.clone());
            columns.insert("seq".into(), n.to_string());
            let mut extra = serde_json::Map::new();
            extra.insert("text".into(), serde_json::Value::String(entry.clone()));
            rows.insert(
                place,
                proposed(Row {
                    command: format!("{PROPOSED}{line}"),
                    columns,
                    extra,
                    at: None,
                }),
            );
            done.found = true;
            if !tables
                .get("fw_binding")
                .into_iter()
                .flatten()
                .any(|r| r.row().get("policy") == Some(acl.as_str()))
            {
                done.note = Some(format!("No access-group binds {acl}, so the entry decides nothing until the list is bound."));
            }
        }
        Edit::AclEntryRemove { acl, entry } => {
            let Some(rows) = policy_rows(tables, &mut done) else {
                return done;
            };
            let Some(i) = rows.iter().position(|r| {
                r.row().get("name") == Some(acl.as_str()) && same_entry(r.row(), entry)
            }) else {
                return done;
            };
            let gone = rows.remove(i);
            done.found = true;
            if let Some(n) = seq_of(gone.row()) {
                renumber(rows, acl, n, false);
            }
            if !rows
                .iter()
                .any(|r| r.row().get("name") == Some(acl.as_str()))
            {
                let bound = tables.get_mut("fw_binding").map(|b| {
                    let was = b.len();
                    b.retain(|r| r.row().get("policy") != Some(acl.as_str()));
                    was - b.len()
                });
                if bound.unwrap_or(0) > 0 {
                    done.note = Some(format!("{acl} holds no entry after this, and ASA drops the access-group of a list with no entry, so it no longer applies anywhere."));
                }
            }
        }
        Edit::AclRemark { acl, at, removed } => {
            let Some(rows) = policy_rows(tables, &mut done) else {
                return done;
            };
            done.found = true;
            match (at, removed) {
                (Some(n), false) => renumber(rows, acl, *n, true),
                (_, true) => done.note = Some("A remark decides no traffic. The device moves the lines after it up; the policy table does not hold remarks, so a line number given later in the change for this list is not modelled.".into()),
                (None, false) => {}
            }
        }
        Edit::PolicyBind {
            policy,
            interface,
            direction,
        }
        | Edit::PolicyUnbind {
            policy,
            interface,
            direction,
        } => {
            let Some(rows) = policy_rows(tables, &mut done) else {
                return done;
            };
            let bind = matches!(edit, Edit::PolicyBind { .. });
            if bind
                && !rows
                    .iter()
                    .any(|r| r.row().get("name") == Some(policy.as_str()))
            {
                done.refused = Some(format!("The run holds no access list {policy} with an entry, so binding it cannot be modelled."));
                return done;
            }
            let here = |r: &Row| {
                r.get("direction")
                    .is_some_and(|d| d.eq_ignore_ascii_case(direction))
                    && match (interface, r.get("interface")) {
                        (Some(i), Some(j)) => same_port(i, j),
                        (None, None) => true,
                        _ => false,
                    }
            };
            let bindings = tables.entry("fw_binding".to_string()).or_default();
            let was = bindings.len();
            // One list per interface and direction: a new binding replaces the old.
            bindings.retain(|r| {
                !(here(r.row()) && (bind || r.row().get("policy") == Some(policy.as_str())))
            });
            done.found = bind || bindings.len() < was;
            if bind {
                let mut columns = BTreeMap::from([
                    ("policy".to_string(), policy.clone()),
                    ("direction".to_string(), direction.clone()),
                ]);
                if let Some(i) = interface {
                    columns.insert("interface".into(), i.clone());
                }
                bindings.push(proposed(Row {
                    command: format!("{PROPOSED}{line}"),
                    columns,
                    extra: Default::default(),
                    at: None,
                }));
                if bindings.len() <= was {
                    done.note = Some("It takes the place of the list bound there before.".into());
                }
            }
        }
        Edit::NatRuleAdd { rule } => {
            let objects: Vec<Row> = tables
                .get("fw_object")
                .into_iter()
                .flatten()
                .map(|r| r.row().clone())
                .collect();
            let rows = tables.entry("nat_rule".to_string()).or_default();
            if rows.iter().any(|r| nat_is(r.row(), rule)) {
                done.found = true;
                done.note = Some("The device already holds this NAT rule: nothing changes.".into());
                return done;
            }
            if rows.iter().any(|r| nat_section(r.row()).is_none()) {
                done.note = Some("The run's NAT rules do not say their section, so this one is placed after them.".into());
            }
            let mut columns = BTreeMap::from([
                ("type".to_string(), rule.kind.clone()),
                ("orig_src".to_string(), rule.source_real.clone()),
                ("trans_src".to_string(), rule.source_mapped.clone()),
                ("in_zone_if".to_string(), rule.real_if.clone()),
                ("out_zone_if".to_string(), rule.mapped_if.clone()),
            ]);
            let mut extra = serde_json::Map::new();
            extra.insert("nat_section_number".into(), rule.section.to_string().into());
            extra.insert("source_real".into(), rule.source_real.clone().into());
            extra.insert("source_mapped".into(), rule.source_mapped.clone().into());
            if let Some((arrives, leaves)) = &rule.destination {
                columns.insert("orig_dst".into(), arrives.clone());
                columns.insert("trans_dst".into(), leaves.clone());
                extra.insert("destination_real".into(), arrives.clone().into());
                extra.insert("destination_mapped".into(), leaves.clone().into());
            }
            if let Some(svc) = &rule.service {
                columns.insert("service".into(), svc.clone());
            }
            // Each command that read the table holds the rule in its own rows,
            // where ASA reads it, so the first rule that matches in row order
            // is the one ASA applies.
            let commands: Vec<String> = rows
                .iter()
                .map(|r| r.row().command.clone())
                .filter(|c| !c.starts_with(PROPOSED))
                .fold(Vec::new(), |mut v, c| {
                    if !v.contains(&c) {
                        v.push(c);
                    }
                    v
                });
            let order: Vec<Option<&String>> = commands
                .iter()
                .map(Some)
                .chain(commands.is_empty().then_some(None))
                .rev()
                .collect();
            if order.iter().any(|read_as| {
                nat_place(rows, rule, read_as.map(String::as_str), &objects).is_none()
            }) {
                done.note = None;
                done.refused = Some(format!(
                    "ASA reads object NAT's rules by how many addresses each object holds, and the run does not say how many {} or a rule already in the section holds, so where this rule is read cannot be modelled.",
                    rule.source_real
                ));
                return done;
            }
            for read_as in order {
                let place = nat_place(rows, rule, read_as.map(String::as_str), &objects)
                    .unwrap_or(rows.len());
                let mut extra = extra.clone();
                if let Some(c) = read_as {
                    extra.insert(READ_AS.into(), c.clone().into());
                }
                rows.insert(
                    place,
                    proposed(Row {
                        command: format!("{PROPOSED}{line}"),
                        columns: columns.clone(),
                        extra,
                        at: None,
                    }),
                );
            }
            number_nat(rows, rule.section);
            done.found = true;
        }
        Edit::NatRuleRemove { rule } => {
            if let Some(rows) = tables.get_mut("nat_rule") {
                let was = rows.len();
                rows.retain(|r| !nat_is(r.row(), rule));
                done.found = rows.len() < was;
                number_nat(rows, rule.section);
            }
        }
        Edit::Unknown { .. } => {}
    }
    done
}

/// The firewall policy table, where the run holds one the device's
/// access lists are read into; `None`, with why, where it does not.
fn policy_rows<'t, R: RowOf>(tables: &'t mut Tables<R>, done: &mut Done) -> Option<&'t mut Vec<R>> {
    let rows = tables.get_mut("fw_policy").filter(|r| !r.is_empty());
    match rows {
        None => {
            done.refused = Some("The run holds no firewall policy of the device, so its access lists cannot be changed in the model.".into());
            None
        }
        // An FTD's policy is its FMC's; an access list typed on it is not it.
        Some(r) if r.iter().any(|x| x.row().command.starts_with("fmc_")) => {
            done.refused = Some("The device's policy was read from its management centre: an access list typed on the device is not the policy the model follows.".into());
            None
        }
        Some(r) => Some(r),
    }
}

/// A rule's line number in its list.
fn seq_of(r: &Row) -> Option<u32> {
    r.get("seq").and_then(|s| s.trim().parse().ok())
}

/// The list's rules from line `from` on move one down (`up` false: the
/// rules after `from` move one up, closing the gap a removed one left).
fn renumber<R: RowOf>(rows: &mut [R], acl: &str, from: u32, down: bool) {
    for r in rows
        .iter_mut()
        .map(RowOf::row_mut)
        .filter(|r| r.get("name") == Some(acl))
    {
        match seq_of(r) {
            Some(s) if down && s >= from => r.columns.insert("seq".into(), (s + 1).to_string()),
            Some(s) if !down && s > from => r.columns.insert("seq".into(), (s - 1).to_string()),
            _ => None,
        };
    }
}

/// An entry's words as the device compares them: case and spacing aside.
fn entry_key(text: &str) -> String {
    text.split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a policy row is the entry written `entry`.
fn same_entry(r: &Row, entry: &str) -> bool {
    r.extra
        .get("text")
        .and_then(|v| v.as_str())
        .is_some_and(|t| entry_key(t) == entry_key(entry))
}

/// The command whose rows a proposed NAT rule was placed among.
const READ_AS: &str = "proposed_among";

/// A NAT row's section, where the reply says it.
fn nat_section(r: &Row) -> Option<u8> {
    r.extra
        .get("nat_section_number")
        .and_then(|v| v.as_str())
        .and_then(|v| v.trim().parse::<u8>().ok())
}

/// The command a NAT row counts in: its own, or for a proposed rule the
/// command it was placed among.
fn nat_command(r: &Row) -> &str {
    match r.extra.get(READ_AS).and_then(|v| v.as_str()) {
        Some(c) if r.command.starts_with(PROPOSED) => c,
        _ => r.command.as_str(),
    }
}

/// Where among one command's rows ASA reads a NAT rule added: at its
/// `line` in section 1; in object NAT (section 2) in ASA's own order,
/// static rules before dynamic ones and each the fewest real addresses
/// first, then the lowest address, then the object's name; else after the
/// section's rules and ahead of any later section's. `None` where the
/// order depends on how many addresses an object holds and the run does
/// not say.
fn nat_place<R: RowOf>(
    rows: &[R],
    rule: &AsaNat,
    read_as: Option<&str>,
    objects: &[Row],
) -> Option<usize> {
    let mine: Vec<usize> = (0..rows.len())
        .filter(|i| read_as.is_none_or(|c| nat_command(rows[*i].row()) == c))
        .collect();
    let section = |i: &usize| nat_section(rows[*i].row());
    let ours: Vec<usize> = mine
        .iter()
        .copied()
        .filter(|i| section(i) == Some(rule.section))
        .collect();
    let later = mine
        .iter()
        .copied()
        .find(|i| section(i).is_some_and(|s| s > rule.section));
    let end = later
        .or(ours.last().map(|i| i + 1))
        .or(mine.last().map(|i| i + 1))
        .unwrap_or(rows.len());
    match (rule.section, rule.at) {
        (1, Some(n)) => Some(
            ours.iter()
                .copied()
                .find(|i| {
                    rows[*i]
                        .row()
                        .get("seq")
                        .and_then(|s| s.trim().parse::<u32>().ok())
                        .is_some_and(|k| k >= n)
                })
                .unwrap_or(end),
        ),
        (2, _) if ours.is_empty() => Some(end),
        (2, _) => {
            let new = auto_nat_key(&rule.kind, &[&rule.source_real], &rule.source_real, objects)?;
            for i in &ours {
                let r = rows[*i].row();
                let name = r
                    .extra
                    .get("source_real")
                    .and_then(|v| v.as_str())
                    .filter(|v| !v.trim().is_empty())
                    .or_else(|| r.get("orig_src"))
                    .unwrap_or("");
                let written: Vec<&str> = [
                    r.get("orig_src"),
                    r.extra.get("source_real").and_then(|v| v.as_str()),
                ]
                .into_iter()
                .flatten()
                .collect();
                if auto_nat_key(r.get("type").unwrap_or(""), &written, name, objects)? > new {
                    return Some(*i);
                }
            }
            Some(end)
        }
        _ => Some(end),
    }
}

/// How ASA orders an object NAT rule within its section: static before
/// dynamic, then the fewest real addresses, the lowest address, and the
/// object's name. The real source is the first of `written` whose
/// addresses can be counted: an address list as `show nat detail` prints
/// it, or an object the run holds.
fn auto_nat_key(
    kind: &str,
    written: &[&str],
    name: &str,
    objects: &[Row],
) -> Option<(u8, u128, u128, String)> {
    let rank = u8::from(!kind.trim().eq_ignore_ascii_case("static"));
    let (count, first) = written.iter().find_map(|w| addresses_of(w, objects, 0))?;
    Some((rank, count, first, name.trim().to_ascii_lowercase()))
}

/// An address as a number, in its family's width.
fn ip_number(ip: IpAddr) -> (u128, u32) {
    match ip {
        IpAddr::V4(a) => (u128::from(u32::from(a)), 32),
        IpAddr::V6(a) => (u128::from(a), 128),
    }
}

/// How many addresses a list (`10.50.0.0/16, 10.255.50.0/24`), an address,
/// a range or a network object names, and the lowest of them.
fn addresses_of(list: &str, objects: &[Row], depth: usize) -> Option<(u128, u128)> {
    if depth > 8 {
        return None;
    }
    let mut count: u128 = 0;
    let mut first = u128::MAX;
    let mut any = false;
    for piece in list.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (n, f) = piece_addresses(piece).or_else(|| object_addresses(piece, objects, depth))?;
        count = count.saturating_add(n);
        first = first.min(f);
        any = true;
    }
    any.then_some((count, first))
}

fn piece_addresses(p: &str) -> Option<(u128, u128)> {
    match p.to_ascii_lowercase().as_str() {
        "any" | "any4" => return Some((1u128 << 32, 0)),
        "any6" => return Some((u128::MAX, 0)),
        _ => {}
    }
    if let Some((a, z)) = p.split_once('-') {
        let ((a, _), (z, _)) = (
            ip_number(a.trim().parse().ok()?),
            ip_number(z.trim().parse().ok()?),
        );
        return (z >= a).then(|| ((z - a).saturating_add(1), a));
    }
    let (addr, mask) = match p.split_once(char::is_whitespace) {
        Some((a, m)) => (a, Some(m.trim())),
        None => (p, None),
    };
    let (addr, len) = split_prefix(addr, mask);
    let (n, bits) = ip_number(addr.parse().ok()?);
    let len = u32::from(len.unwrap_or(bits as u8)).min(bits);
    let size = 1u128.checked_shl(bits - len).unwrap_or(u128::MAX);
    let low = if len == 0 {
        0
    } else {
        n & !(size.wrapping_sub(1))
    };
    Some((size, low))
}

/// The addresses a network object or group the run holds stands for.
fn object_addresses(name: &str, objects: &[Row], depth: usize) -> Option<(u128, u128)> {
    let rows: Vec<&Row> = objects
        .iter()
        .filter(|r| {
            r.get("name").is_some_and(|n| n.trim() == name)
                && corelens_path::model::object_class(r)
                    == corelens_path::model::ObjectClass::Address
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    let mut count: u128 = 0;
    let mut first = u128::MAX;
    for r in rows {
        let item = if let Some(m) = r.get("member").filter(|m| !m.trim().is_empty()) {
            addresses_of(m, objects, depth + 1)?
        } else if let Some(h) = r.get("host").filter(|h| !h.trim().is_empty()) {
            piece_addresses(h.trim())?
        } else if let Some(n) = r.get("network").filter(|n| !n.trim().is_empty()) {
            match r.get("mask").map(str::trim).filter(|m| !m.is_empty()) {
                Some(m) if m.contains('.') => piece_addresses(&format!("{} {m}", n.trim()))?,
                Some(m) => piece_addresses(&format!("{}/{m}", n.trim()))?,
                None => piece_addresses(n.trim())?,
            }
        } else if let (Some(a), Some(z)) = (r.get("range_start"), r.get("range_end")) {
            piece_addresses(&format!("{}-{}", a.trim(), z.trim()))?
        } else {
            return None;
        };
        count = count.saturating_add(item.0);
        first = first.min(item.1);
    }
    Some((count, first))
}

/// Each row of the section and the line `show nat` numbers its rule by.
/// Two commands may each have read the section, so each command's rows,
/// with the rules proposed among them, are counted apart.
fn nat_numbers<R: RowOf>(rows: &[R], section: u8) -> Vec<(usize, u32)> {
    let mut count: BTreeMap<&str, u32> = BTreeMap::new();
    let mut out = Vec::new();
    for i in (0..rows.len()).filter(|i| nat_section(rows[*i].row()) == Some(section)) {
        let n = count.entry(nat_command(rows[i].row())).or_insert(0);
        *n += 1;
        out.push((i, *n));
    }
    out
}

/// The section's NAT rules numbered in their order, as `show nat` numbers
/// them: what a rewrite names a rule by.
fn number_nat<R: RowOf>(rows: &mut [R], section: u8) {
    for (i, n) in nat_numbers(rows, section) {
        rows[i]
            .row_mut()
            .columns
            .insert("seq".into(), n.to_string());
    }
}

/// A NAT row's service words as written (`tcp www 8080`), where it names
/// a service: `show nat`'s protocol, real and mapped service, or the
/// service column of a rule proposed.
fn nat_service(r: &Row) -> Option<String> {
    let words: Vec<&str> = ["service_protocol", "service_real", "service_mapped"]
        .iter()
        .filter_map(|k| r.extra.get(*k).and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .collect();
    if !words.is_empty() {
        return Some(entry_key(&words.join(" ")));
    }
    r.get("service").map(entry_key).filter(|v| !v.is_empty())
}

/// Whether a NAT row is the rule: its interfaces, kind, real and mapped
/// sources and destinations, and service, as written. Two rules that
/// differ only by their service are two rules on the device.
fn nat_is(r: &Row, rule: &AsaNat) -> bool {
    let same =
        |a: Option<&str>, b: &str| a.is_some_and(|a| a.trim().eq_ignore_ascii_case(b.trim()));
    // A template writes a field it did not find as empty.
    let written = |k: &str, column: &str| {
        r.extra
            .get(k)
            .and_then(|v| v.as_str())
            .filter(|v| !v.trim().is_empty())
            .or_else(|| r.get(column))
    };
    let section = r
        .extra
        .get("nat_section_number")
        .and_then(|v| v.as_str())
        .and_then(|v| v.trim().parse::<u8>().ok());
    same(r.get("in_zone_if"), &rule.real_if)
        && same(r.get("out_zone_if"), &rule.mapped_if)
        && same(r.get("type"), &rule.kind)
        && same(written("source_real", "orig_src"), &rule.source_real)
        && same(written("source_mapped", "trans_src"), &rule.source_mapped)
        && section.is_none_or(|s| s == rule.section || (rule.section != 2 && s != 2))
        && match &rule.destination {
            Some((arrives, leaves)) => {
                same(written("destination_real", "orig_dst"), arrives)
                    && same(written("destination_mapped", "trans_dst"), leaves)
            }
            None => written("destination_real", "orig_dst").is_none(),
        }
        && nat_service(r)
            == rule
                .service
                .as_deref()
                .map(entry_key)
                .filter(|v| !v.is_empty())
}

/// Why an edit that is modelled could not be applied to this run.
fn not_found(edit: &Edit, device: &str) -> String {
    match edit {
        Edit::InterfaceShutdown { interface } => {
            format!("The run holds no interface {interface} on {device}.")
        }
        Edit::TrunkVlanAdd { interface, .. } | Edit::TrunkVlanRemove { interface, .. } => {
            format!("The run holds no trunk {interface} on {device}.")
        }
        Edit::StaticRouteRemove { prefix, .. } => format!(
            "The run holds no static route to {prefix} on {device} through what the line names."
        ),
        Edit::StaticRouteAdd { prefix, .. } => {
            format!("{prefix} is not a prefix the model can hold.")
        }
        Edit::AclEntryRemove { acl, entry } => {
            format!("The run holds no entry \"{entry}\" in {acl} on {device}.")
        }
        Edit::PolicyUnbind {
            policy,
            interface,
            direction,
        } => match interface {
            Some(i) => {
                format!("The run holds no binding of {policy} {direction} on {i} on {device}.")
            }
            None => format!("The run holds no global binding of {policy} on {device}."),
        },
        Edit::NatRuleRemove { .. } => format!("The run holds no such NAT rule on {device}."),
        Edit::AclEntryAdd { .. }
        | Edit::AclRemark { .. }
        | Edit::PolicyBind { .. }
        | Edit::NatRuleAdd { .. } => format!("The change could not be applied to {device}'s rows."),
        Edit::Unknown { reason } => reason.clone(),
    }
}

/// The run and its devices' rows with `lines` applied on `device`, each
/// line's edits as applied, and the routes it added or removed there.
pub fn apply(
    inputs: &[DeviceIn],
    run: &Run,
    device: &str,
    lines: &[ProposedLine],
) -> (Vec<DeviceIn>, Run, Vec<LineEdit>, Vec<RouteChange>) {
    let graph = corelens_topology::build(inputs);
    let key = name_key(device);
    let ids: Vec<String> = graph
        .nodes
        .iter()
        .find(|n| name_key(&n.name) == key)
        .map(|n| n.device_ids.clone())
        .unwrap_or_default();
    let mut inputs = inputs.to_vec();
    let mut run = run.clone();
    let name = run
        .device(device)
        .map(|d| d.name.clone())
        .unwrap_or_else(|| device.trim().to_string());
    let at = run.devices.iter().position(|d| name_key(&d.name) == key);
    let mut out = Vec::new();
    let mut routes: Vec<RouteChange> = Vec::new();
    // Lists a remark was removed from earlier in the change: the device
    // moves the lines after it up, and the policy table holds no remarks
    // to say where it was, so a line number given after it is not known.
    let mut unnumbered: BTreeSet<String> = BTreeSet::new();
    for l in lines {
        let mut edits = edits_of(l);
        let mut note = None;
        for e in edits.iter_mut() {
            match &*e {
                Edit::Unknown { .. } => continue,
                Edit::AclEntryAdd {
                    acl, at: Some(n), ..
                }
                | Edit::AclRemark {
                    acl,
                    at: Some(n),
                    removed: false,
                } if unnumbered.contains(acl) => {
                    *e = Edit::Unknown { reason: format!("A remark removed from {acl} earlier in the change moves the lines after it up on the device, and the run's policy table holds no remarks to say where it was, so where line {n} falls is not known.") };
                    continue;
                }
                Edit::AclRemark {
                    acl, removed: true, ..
                } => {
                    unnumbered.insert(acl.clone());
                }
                _ => {}
            }
            let cite = Cite {
                device: name.clone(),
                command: format!("{PROPOSED}{}", l.line),
                ran_at: 0,
            };
            let mut found = false;
            let mut refused = None;
            let mut silenced: Vec<IpAddr> = Vec::new();
            for d in inputs.iter_mut().filter(|d| ids.contains(&d.device_id)) {
                let done = apply_edit(&mut d.tables, e, &l.line, &|r| r);
                found |= done.found;
                refused = refused.or(done.refused);
                silenced.extend(done.silenced);
            }
            if let Some(i) = at {
                let old: Vec<CitedRow> =
                    run.devices[i].tables.values().flatten().cloned().collect();
                let done = apply_edit(&mut run.devices[i].tables, e, &l.line, &|row| CitedRow {
                    row,
                    cite: cite.clone(),
                });
                found &= done.found;
                refused = refused.or(done.refused.clone());
                note = note.or(done.note.clone());
                // Each routing table's change once: the routing table's
                // where it was collected, else the forwarding table's.
                let table = if run.devices[i]
                    .tables
                    .get("route")
                    .is_some_and(|r| !r.is_empty())
                {
                    "route"
                } else {
                    "fib"
                };
                if matches!(
                    e,
                    Edit::StaticRouteAdd { .. } | Edit::StaticRouteRemove { .. }
                ) {
                    for (_, row) in done.removed.iter().filter(|(t, _)| t == table) {
                        let cites = old
                            .iter()
                            .find(|c| &c.row == row)
                            .map(|c| vec![c.cite.clone()])
                            .unwrap_or_default();
                        routes.push(RouteChange {
                            device: name.clone(),
                            vrf: vrf_of(row),
                            prefix: prefix_text(row),
                            change: RouteMove::Removed,
                            line: l.line.clone(),
                            cites,
                        });
                    }
                    if let (Edit::StaticRouteAdd { vrf, prefix, .. }, true) =
                        (&*e, done.found && done.note.is_none())
                    {
                        routes.push(RouteChange {
                            device: name.clone(),
                            vrf: vrf.clone(),
                            prefix: prefix.clone(),
                            change: RouteMove::Added,
                            line: l.line.clone(),
                            cites: vec![cite.clone()],
                        });
                    }
                }
            } else {
                found = false;
            }
            if !found {
                *e = Edit::Unknown {
                    reason: refused.unwrap_or_else(|| not_found(e, &name)),
                };
            } else if !silenced.is_empty() {
                // Another device's ARP entry for an address that no longer
                // answers would age out.
                let answers = |r: &Row| {
                    !r.get("ip")
                        .and_then(|a| a.trim().parse::<IpAddr>().ok())
                        .is_some_and(|a| silenced.contains(&a))
                };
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
        let modelled =
            !edits.is_empty() && edits.iter().all(|e| !matches!(e, Edit::Unknown { .. }));
        out.push(LineEdit {
            block: l.block.clone(),
            line: l.line.clone(),
            edits,
            modelled,
            note,
        });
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
    let nowhere = !f.after.is_empty()
        && f.after
            .iter()
            .all(|p| matches!(p.ending, Ending::Dropped { .. } | Ending::Loop { .. }));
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
pub fn change(
    inputs: &[DeviceIn],
    run: &Run,
    device: &str,
    lines: &[ProposedLine],
    flows: &[Flow],
) -> ChangeSweep {
    let before = Net::build(inputs, &corelens_topology::build(inputs));
    let (edited, after_run, edits, routes) = apply(inputs, run, device, lines);
    let after = Net::build(&edited, &corelens_topology::build(&edited));
    let name = before
        .find_box(device)
        .map(|b| before.boxes[b].name.clone())
        .unwrap_or_else(|| device.trim().to_string());
    let mut down = Down::default();
    let mut vlans_off = Vec::new();
    for e in edits.iter().filter(|l| l.modelled).flat_map(|l| &l.edits) {
        match e {
            Edit::InterfaceShutdown { interface } => down.links.push(DownLink {
                device: name.clone(),
                interface: interface.clone(),
            }),
            Edit::TrunkVlanRemove { interface, vlan } => vlans_off.push(VlanOff {
                device: name.clone(),
                interface: interface.clone(),
                vlan: vlan.to_string(),
            }),
            _ => {}
        }
    }
    let modelled = edits.iter().filter(|l| l.modelled).count();
    let n = edits.len();
    // What the change takes down loses its way as a failure of it would.
    let prefixes = if down.links.is_empty() {
        Vec::new()
    } else {
        sweep::sweep(&before, run, &down, &[]).prefixes
    };
    let flows = retrace_models(
        (&before, run),
        (&after, &after_run),
        &down,
        &vlans_off,
        flows,
    )
    .into_iter()
    .map(|impact| {
        // A line not modelled may drop what the lines modelled leave
        // delivered, or deny what they allow, so neither is said. A
        // flow they leave with no way, or denied, is still said: a
        // warning a line left out might undo is shown, not hidden.
        let delivered = impact
            .after
            .iter()
            .any(|p| matches!(p.ending, Ending::Delivered { .. }));
        let result = match judge(&impact) {
            v @ FlowVerdict::Unjudged { .. } => v,
            FlowVerdict::Unchanged if modelled < n => FlowVerdict::Unjudged {
                reason: format!(
                    "{} A line not modelled may change it.",
                    summary(modelled, n)
                ),
            },
            _ if modelled < n && delivered => FlowVerdict::Unjudged {
                reason: format!(
                    "{} A line not modelled may drop or deny it on the way it takes.",
                    summary(modelled, n)
                ),
            },
            v => v,
        };
        FlowSweep { result, impact }
    })
    .collect();
    let mut limits: Vec<String> = sweep::LIMITS.iter().map(|l| l.to_string()).collect();
    limits.push(CHANGE_LIMIT.to_string());
    ChangeSweep {
        limits,
        device: name,
        modelled,
        lines: n,
        summary: summary(modelled, n),
        edits,
        down,
        routes,
        prefixes,
        flows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(object: Object, change: Change) -> Touched {
        Touched {
            device: "R1".into(),
            object,
            change,
        }
    }

    fn line(text: &str, touched: Vec<Touched>) -> ProposedLine {
        ProposedLine {
            block: None,
            line: text.into(),
            touched,
            ..ProposedLine::default()
        }
    }

    fn row(command: &str, columns: &[(&str, &str)]) -> Row {
        Row {
            command: command.into(),
            columns: columns
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: Default::default(),
            at: None,
        }
    }

    #[test]
    fn each_line_kind_becomes_its_edit_and_anything_else_is_unknown() {
        let shut = line(
            "shutdown",
            vec![t(
                Object::Interface {
                    name: "Vlan30".into(),
                },
                Change::Down,
            )],
        );
        assert_eq!(
            edits_of(&shut),
            vec![Edit::InterfaceShutdown {
                interface: "Vlan30".into()
            }]
        );
        let trunk = line(
            "switchport trunk allowed vlan 10,20,99",
            vec![t(
                Object::TrunkVlan {
                    interface: "Port-channel13".into(),
                    vlan: 30,
                },
                Change::Removed,
            )],
        );
        assert_eq!(
            edits_of(&trunk),
            vec![Edit::TrunkVlanRemove {
                interface: "Port-channel13".into(),
                vlan: 30
            }]
        );
        let route = line(
            "ip route vrf A 10.9.0.0 255.255.0.0 Vlan30 10.30.0.5 200 name lab",
            vec![t(
                Object::Route {
                    vrf: "A".into(),
                    prefix: "10.9.0.0".into(),
                    mask: 16,
                },
                Change::Changed,
            )],
        );
        assert_eq!(
            edits_of(&route),
            vec![Edit::StaticRouteAdd {
                vrf: "A".into(),
                prefix: "10.9.0.0/16".into(),
                next_hop: Some("10.30.0.5".into()),
                interface: Some("Vlan30".into()),
                distance: Some(200)
            }]
        );
        let gone = line(
            "ip route 0.0.0.0 0.0.0.0 10.0.1.2",
            vec![t(
                Object::Route {
                    vrf: String::new(),
                    prefix: "0.0.0.0".into(),
                    mask: 0,
                },
                Change::Removed,
            )],
        );
        assert_eq!(
            edits_of(&gone),
            vec![Edit::StaticRouteRemove {
                vrf: String::new(),
                prefix: "0.0.0.0/0".into(),
                next_hop: Some("10.0.1.2".into()),
                interface: None
            }]
        );
        let bgp = line(
            "router bgp 65000",
            vec![t(
                Object::RoutingProcess {
                    proto: "bgp".into(),
                    id: Some("65000".into()),
                },
                Change::Changed,
            )],
        );
        assert!(
            matches!(&edits_of(&bgp)[..], [Edit::Unknown { reason }] if reason.contains("not recomputed"))
        );
        assert!(matches!(
            &edits_of(&line("banner motd x", vec![]))[..],
            [Edit::Unknown { .. }]
        ));
        let desc = line(
            "description spare",
            vec![t(
                Object::Interface {
                    name: "Gi1/0/1".into(),
                },
                Change::Changed,
            )],
        );
        assert!(matches!(&edits_of(&desc)[..], [Edit::Unknown { .. }]));
    }

    #[test]
    fn an_asa_s_lines_become_access_list_binding_and_nat_edits() {
        let read = |_: &str| Some(BTreeMap::from([("action".to_string(), "deny".to_string())]));
        let typed: Vec<String> = [
            "access-list OUT line 2 extended deny ip any host 192.0.2.10",
            "no access-list OUT extended permit tcp any any eq www",
            "access-list OUT line 1 remark example",
            "access-group OUT in interface outside",
            "no access-group GLOBAL-ACL global",
            "nat (inside,outside) after-auto source dynamic any interface",
            "object network WEB",
            " nat (dmz,outside) static 198.51.100.20 service tcp www www",
            "exit",
            "crypto ikev2 enable outside",
        ]
        .iter()
        .map(|l| l.to_string())
        .collect();
        let lines = asa_lines("FW", &typed, &read);
        let edits: Vec<Vec<Edit>> = lines.iter().map(edits_of).collect();
        assert_eq!(lines.len(), 8, "framing is not a line: {lines:#?}");
        assert!(
            matches!(&edits[0][..], [Edit::AclEntryAdd { acl, at: Some(2), entry, read }] if acl == "OUT" && entry == "access-list OUT extended deny ip any host 192.0.2.10" && read.get("action").map(String::as_str) == Some("deny"))
        );
        assert_eq!(
            edits[1],
            vec![Edit::AclEntryRemove {
                acl: "OUT".into(),
                entry: "access-list OUT extended permit tcp any any eq www".into()
            }]
        );
        assert_eq!(
            edits[2],
            vec![Edit::AclRemark {
                acl: "OUT".into(),
                at: Some(1),
                removed: false
            }]
        );
        assert_eq!(
            edits[3],
            vec![Edit::PolicyBind {
                policy: "OUT".into(),
                interface: Some("outside".into()),
                direction: "in".into()
            }]
        );
        assert_eq!(
            edits[4],
            vec![Edit::PolicyUnbind {
                policy: "GLOBAL-ACL".into(),
                interface: None,
                direction: "global".into()
            }]
        );
        let Edit::NatRuleAdd { rule } = &edits[5][0] else {
            panic!("{:?}", edits[5])
        };
        assert_eq!(
            (
                rule.section,
                rule.kind.as_str(),
                rule.source_real.as_str(),
                rule.source_mapped.as_str()
            ),
            (3, "dynamic", "any", "interface")
        );
        let Edit::NatRuleAdd { rule } = &edits[6][0] else {
            panic!("{:?}", edits[6])
        };
        assert_eq!(
            (
                rule.section,
                rule.real_if.as_str(),
                rule.source_real.as_str(),
                rule.source_mapped.as_str(),
                rule.service.as_deref()
            ),
            (2, "dmz", "WEB", "198.51.100.20", Some("tcp www www"))
        );
        assert_eq!(lines[6].block.as_deref(), Some("object network WEB"));
        assert!(
            matches!(&edits[7][..], [Edit::Unknown { reason }] if reason.contains("none of them"))
        );
    }

    #[test]
    fn twice_nat_is_read_with_its_destination_and_line() {
        let r = asa_nat(None, "no nat (inside,outside) line 2 source static SITE SITE destination static HQ HQ-REAL no-proxy-arp route-lookup").unwrap();
        assert_eq!((r.section, r.at, r.kind.as_str()), (1, Some(2), "static"));
        assert_eq!(r.destination, Some(("HQ".into(), "HQ-REAL".into())));
        assert_eq!(
            asa_nat(
                None,
                "nat (inside,outside) source dynamic any pat-pool POOL"
            )
            .unwrap()
            .source_mapped,
            "pat-pool POOL"
        );
        // An inactive rule translates nothing; object NAT needs its object.
        assert_eq!(
            asa_nat(None, "nat (inside,outside) source static A B inactive"),
            None
        );
        assert_eq!(
            asa_nat(None, "nat (dmz,outside) static 198.51.100.20"),
            None
        );
    }

    #[test]
    fn an_entry_goes_in_at_its_line_and_the_rules_after_it_move_down_and_back() {
        let p = |seq: &str, text: &str| {
            let mut r = row(
                "show_running_config_access_list",
                &[("name", "OUT"), ("seq", seq), ("action", "permit")],
            );
            r.extra
                .insert("text".into(), serde_json::Value::String(text.into()));
            r
        };
        let mut tables: Tables<Row> = BTreeMap::new();
        tables.insert(
            "fw_policy".into(),
            vec![
                p("2", "access-list OUT extended permit tcp any any eq www"),
                p("4", "access-list OUT extended permit tcp any any eq https"),
            ],
        );
        tables.insert(
            "fw_binding".into(),
            vec![row(
                "b",
                &[
                    ("policy", "OUT"),
                    ("interface", "outside"),
                    ("direction", "in"),
                ],
            )],
        );
        let add = Edit::AclEntryAdd {
            acl: "OUT".into(),
            at: Some(3),
            entry: "access-list OUT extended deny ip any any".into(),
            read: BTreeMap::from([("action".to_string(), "deny".to_string())]),
        };
        let line = "access-list OUT line 3 extended deny ip any any";
        assert!(apply_edit(&mut tables, &add, line, &|r| r).found);
        let seqs: Vec<(&str, &str)> = tables["fw_policy"]
            .iter()
            .map(|r| (r.get("seq").unwrap(), r.get("action").unwrap()))
            .collect();
        assert_eq!(seqs, vec![("2", "permit"), ("3", "deny"), ("5", "permit")]);
        assert_eq!(tables["fw_policy"][1].command, format!("{PROPOSED}{line}"));
        let remove = |entry: &str| Edit::AclEntryRemove {
            acl: "OUT".into(),
            entry: entry.into(),
        };
        // Case and spacing aside, as the device compares them.
        assert!(
            apply_edit(
                &mut tables,
                &remove("access-list  OUT extended DENY ip any any"),
                "no …",
                &|r| r
            )
            .found
        );
        let seqs: Vec<&str> = tables["fw_policy"]
            .iter()
            .map(|r| r.get("seq").unwrap())
            .collect();
        assert_eq!(seqs, vec!["2", "4"]);
        // The list's last entry removed: its binding goes with it.
        apply_edit(
            &mut tables,
            &remove("access-list OUT extended permit tcp any any eq www"),
            "no …",
            &|r| r,
        );
        let done = apply_edit(
            &mut tables,
            &remove("access-list OUT extended permit tcp any any eq https"),
            "no …",
            &|r| r,
        );
        assert!(done.found && done.note.is_some() && tables["fw_binding"].is_empty());
        // No policy table at all: refused, with why.
        let mut none: Tables<Row> = BTreeMap::new();
        let done = apply_edit(&mut none, &add, line, &|r| r);
        assert!(
            !done.found
                && done
                    .refused
                    .is_some_and(|r| r.contains("no firewall policy"))
        );
    }

    #[test]
    fn the_mapping_s_entries_are_one_line_each() {
        let a = t(
            Object::TrunkVlan {
                interface: "Po13".into(),
                vlan: 30,
            },
            Change::Removed,
        );
        let b = t(
            Object::TrunkVlan {
                interface: "Po13".into(),
                vlan: 40,
            },
            Change::Removed,
        );
        let block = Some("interface Port-channel13".to_string());
        let lines = lines_of([
            (
                block.clone(),
                "switchport trunk allowed vlan 10".to_string(),
                Some(a.clone()),
            ),
            (
                block.clone(),
                "switchport trunk allowed vlan 10".to_string(),
                Some(b.clone()),
            ),
            (None, "router bgp 1".to_string(), None),
        ]);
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
        assert_eq!(
            vlan_text(&[10, 20, 30, 31, 32, 99].into_iter().collect()),
            "10,20,30-32,99"
        );
        assert_eq!(vlan_text(&BTreeSet::new()), "none");
    }

    #[test]
    fn a_shut_interface_loses_its_attached_routes_arp_macs_and_groups_and_keeps_the_rest() {
        let mut tables: Tables<Row> = BTreeMap::new();
        tables.insert(
            "interface".into(),
            vec![
                row("i", &[("name", "Vl30"), ("admin", "up"), ("oper", "up")]),
                row("i", &[("name", "Vl20"), ("admin", "up")]),
            ],
        );
        tables.insert(
            "route".into(),
            vec![
                row(
                    "r",
                    &[
                        ("prefix", "10.30.0.0"),
                        ("mask", "24"),
                        ("proto", "C"),
                        ("interface", "Vlan30"),
                    ],
                ),
                row(
                    "r",
                    &[
                        ("prefix", "10.30.0.2"),
                        ("mask", "32"),
                        ("proto", "L"),
                        ("interface", "Vlan30"),
                    ],
                ),
                row(
                    "r",
                    &[
                        ("prefix", "10.0.0.0"),
                        ("mask", "8"),
                        ("proto", "O"),
                        ("interface", "Vlan30"),
                        ("next_hop", "10.30.0.3"),
                    ],
                ),
            ],
        );
        tables.insert(
            "arp".into(),
            vec![
                row("a", &[("ip", "10.30.0.21"), ("interface", "Vlan30")]),
                row("a", &[("ip", "10.20.0.21"), ("interface", "Vlan20")]),
            ],
        );
        tables.insert(
            "fhrp".into(),
            vec![row("f", &[("interface", "Vl30"), ("vip", "10.30.0.1")])],
        );
        let done = apply_edit(
            &mut tables,
            &Edit::InterfaceShutdown {
                interface: "Vlan30".into(),
            },
            "shutdown",
            &|r| r,
        );
        assert!(done.found);
        assert_eq!(
            tables["interface"][0].get("admin"),
            Some("administratively down")
        );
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
        tables.insert(
            "route".into(),
            vec![row(
                "r",
                &[
                    ("prefix", "10.9.0.0"),
                    ("mask", "16"),
                    ("proto", "O"),
                    ("next_hop", "10.0.1.2"),
                ],
            )],
        );
        let add = Edit::StaticRouteAdd {
            vrf: String::new(),
            prefix: "10.9.0.0/16".into(),
            next_hop: Some("10.0.1.6".into()),
            interface: None,
            distance: None,
        };
        let done = apply_edit(
            &mut tables,
            &add,
            "ip route 10.9.0.0 255.255.0.0 10.0.1.6",
            &|r| r,
        );
        assert!(done.found && done.note.is_none());
        let rows = &tables["route"];
        assert_eq!(
            rows.len(),
            1,
            "the OSPF route leaves the table for the static one"
        );
        assert_eq!(
            rows[0].command,
            "proposed, not collected: ip route 10.9.0.0 255.255.0.0 10.0.1.6"
        );
        assert_eq!(rows[0].get("next_hop"), Some("10.0.1.6"));
        // A floating static stays out.
        let mut t2: Tables<Row> = BTreeMap::new();
        t2.insert(
            "route".into(),
            vec![row(
                "r",
                &[("prefix", "10.9.0.0"), ("mask", "16"), ("proto", "O")],
            )],
        );
        let floating = Edit::StaticRouteAdd {
            vrf: String::new(),
            prefix: "10.9.0.0/16".into(),
            next_hop: Some("10.0.1.6".into()),
            interface: None,
            distance: Some(250),
        };
        let done = apply_edit(
            &mut t2,
            &floating,
            "ip route 10.9.0.0 255.255.0.0 10.0.1.6 250",
            &|r| r,
        );
        assert!(done.note.is_some() && t2["route"].len() == 1 && t2["route"][0].command == "r");
        // Removed through another next hop: not there.
        let remove = Edit::StaticRouteRemove {
            vrf: String::new(),
            prefix: "10.9.0.0/16".into(),
            next_hop: Some("10.0.1.9".into()),
            interface: None,
        };
        assert!(
            !apply_edit(
                &mut tables,
                &remove,
                "ip route 10.9.0.0 255.255.0.0 10.0.1.9",
                &|r| r
            )
            .found
        );
        let remove = Edit::StaticRouteRemove {
            vrf: String::new(),
            prefix: "10.9.0.0/16".into(),
            next_hop: Some("10.0.1.6".into()),
            interface: None,
        };
        assert!(
            apply_edit(
                &mut tables,
                &remove,
                "ip route 10.9.0.0 255.255.0.0 10.0.1.6",
                &|r| r
            )
            .found
        );
        assert!(tables["route"].is_empty());
    }

    /// A static route with the distance of the one installed joins it:
    /// the device forwards over both, so the forwarding table keeps its
    /// entry. One with a lower distance takes the place of the one it
    /// beats, a static one included, and is never merged with it.
    #[test]
    fn a_static_route_joins_one_of_equal_distance_and_replaces_one_of_a_higher() {
        let mut tables: Tables<Row> = BTreeMap::new();
        tables.insert(
            "route".into(),
            vec![row(
                "r",
                &[
                    ("prefix", "0.0.0.0"),
                    ("mask", "0"),
                    ("proto", "S*"),
                    ("next_hop", "203.0.113.1"),
                ],
            )],
        );
        tables.insert(
            "fib".into(),
            vec![row(
                "show_ip_cef",
                &[
                    ("prefix", "0.0.0.0"),
                    ("mask", "0"),
                    ("next_hop", "203.0.113.1"),
                ],
            )],
        );
        let add = Edit::StaticRouteAdd {
            vrf: String::new(),
            prefix: "0.0.0.0/0".into(),
            next_hop: Some("203.0.113.9".into()),
            interface: None,
            distance: None,
        };
        let done = apply_edit(
            &mut tables,
            &add,
            "ip route 0.0.0.0 0.0.0.0 203.0.113.9",
            &|r| r,
        );
        assert!(
            done.found && done.note.is_none() && done.removed.is_empty(),
            "{:?}",
            done.removed
        );
        for table in ["route", "fib"] {
            let hops: BTreeSet<&str> = tables[table]
                .iter()
                .filter_map(|r| r.get("next_hop"))
                .collect();
            assert_eq!(
                hops,
                BTreeSet::from(["203.0.113.1", "203.0.113.9"]),
                "{table}"
            );
        }

        // A static at distance 5, and only the routing table collected.
        let mut tables: Tables<Row> = BTreeMap::new();
        tables.insert(
            "route".into(),
            vec![row(
                "r",
                &[
                    ("prefix", "10.9.0.0"),
                    ("mask", "16"),
                    ("proto", "S"),
                    ("next_hop", "10.0.1.2"),
                    ("ad", "5"),
                ],
            )],
        );
        let add = Edit::StaticRouteAdd {
            vrf: String::new(),
            prefix: "10.9.0.0/16".into(),
            next_hop: Some("10.0.1.66".into()),
            interface: None,
            distance: Some(1),
        };
        let done = apply_edit(
            &mut tables,
            &add,
            "ip route 10.9.0.0 255.255.0.0 10.0.1.66 1",
            &|r| r,
        );
        assert!(done.found && done.note.is_none());
        let hops: Vec<&str> = tables["route"]
            .iter()
            .filter_map(|r| r.get("next_hop"))
            .collect();
        assert_eq!(
            hops,
            vec!["10.0.1.66"],
            "the distance 5 route is no longer installed"
        );
        assert_eq!(done.removed.len(), 1);
    }
}
