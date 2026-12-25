//! Named questions asked of one collection run, answered from its rows.
//!
//! Each question has typed arguments ([`QUERIES`]) and answers with facts,
//! each naming the rows it rests on by their cites (run, device, table,
//! command, command log line, time and evidence handle), and with the
//! tables that hold nothing for a device in scope and why ([`Coverage`]):
//! an empty table is never read as "none". A device or VLAN the run does
//! not hold is refused with what it could be, never guessed.
//!
//! The answers say what the run saw, when it saw it: a MAC was "seen on" a
//! port in a run at a time, never "is at" one.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use corelens_diagnose::analyses::{canon_port, vlan_set};
use corelens_diagnose::model::TopoLink;
use corelens_topology::identity::{name_key, split_prefix};
use corelens_topology::ifname::mac as mac_of;
use corelens_topology::links::PortNames;
use corelens_topology::{is_tunnel_port, DeviceIn, Row};
use serde::Serialize;
use serde_json::{json, Value};

use crate::adapt::{adapt, analyse, bundles, device_name, Adapted, Source, State};
use crate::cite::{hash_of, row_handle, when, AtKind, Cite, Coverage};

/// The most facts one answer holds; the rest are counted and the answer
/// says how to narrow it.
pub const MAX_FACTS: usize = 200;

/// One argument of a question.
pub struct ArgSpec {
    pub name: &'static str,
    /// `string` or `integer`.
    pub kind: &'static str,
    pub required: bool,
    pub about: &'static str,
}

/// One question and its arguments.
pub struct QuerySpec {
    pub name: &'static str,
    pub about: &'static str,
    pub args: &'static [ArgSpec],
}

const fn arg(
    name: &'static str,
    kind: &'static str,
    required: bool,
    about: &'static str,
) -> ArgSpec {
    ArgSpec {
        name,
        kind,
        required,
        about,
    }
}

/// Every question, in the order `list` gives them.
pub const QUERIES: &[QuerySpec] = &[
    QuerySpec {
        name: "locate",
        about: "Where a MAC, an address or a name was seen: the switch and port each MAC table learned it on, the likeliest port first (it leads to no other device: no LLDP or CDP neighbour, no link the run draws, not a trunk or a tunnel; at most one is), the ARP entries and the devices' own addresses for an address, the devices and neighbours of that name for a name.",
        args: &[arg("what", "string", true, "A MAC in any spelling, an IPv4 or IPv6 address, or a name.")],
    },
    QuerySpec {
        name: "ports_in_vlan",
        about: "The ports in a VLAN on every device: access ports in it, trunks that allow it, and ports a VLAN table lists in it.",
        args: &[arg("vlan", "integer", true, "The VLAN, 1 to 4094.")],
    },
    QuerySpec {
        name: "trunk_vlan_not_on_far_side",
        about: "Trunks whose two ends allow different VLANs: the allowed lists at both ends of each trunk whose two ends the run collected, compared by Diagnose's own analysis.",
        args: &[arg("vlan", "integer", false, "Only this VLAN.")],
    },
    QuerySpec {
        name: "who_routes",
        about: "Which route each device would use for an address or prefix: its longest match in the routing table, every equal-cost route of that length, and the devices with none.",
        args: &[arg("prefix", "string", true, "An address or a prefix (10.30.0.5, 10.30.0.0/24)."), arg("vrf", "string", false, "The VRF; the default table when not given.")],
    },
    QuerySpec {
        name: "devices",
        about: "The devices the run collected: name, address reached on, platform, role, model, serial and version.",
        args: &[arg("filter", "string", false, "Only devices whose name, address, platform, role, model or serial holds this text.")],
    },
    QuerySpec {
        name: "neighbors_of",
        about: "What one device's LLDP and CDP tables saw on each of its ports.",
        args: &[arg("name", "string", true, "The device, by name as devices lists it.")],
    },
    QuerySpec {
        name: "interfaces",
        about: "Ports and their state (up, down, admin-down, err-disabled), VLAN, speed, duplex and description.",
        args: &[arg("on", "string", false, "Only this device, by name."), arg("state", "string", false, "Only ports in this state: up, down, admin-down or err-disabled.")],
    },
];

/// The questions and their arguments, as `list` answers.
pub fn list() -> Value {
    Value::Array(
        QUERIES
            .iter()
            .map(|q| {
                json!({
                    "query": q.name,
                    "about": q.about,
                    "args": q.args.iter().map(|a| json!({ "name": a.name, "type": a.kind, "required": a.required, "about": a.about })).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

/// The port states `interfaces` takes, in the analyses' words.
const STATES: &[&str] = &["up", "down", "admin-down", "err-disabled"];

/// A question with its arguments checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    Locate {
        what: String,
    },
    PortsInVlan {
        vlan: u16,
    },
    TrunkVlanNotOnFarSide {
        vlan: Option<u16>,
    },
    WhoRoutes {
        prefix: String,
        vrf: Option<String>,
    },
    Devices {
        filter: Option<String>,
    },
    NeighborsOf {
        name: String,
    },
    Interfaces {
        on: Option<String>,
        state: Option<String>,
    },
}

fn names() -> String {
    QUERIES
        .iter()
        .map(|q| q.name)
        .collect::<Vec<_>>()
        .join(", ")
}

impl Query {
    /// `name` with `args` (an object, or nothing), checked against its
    /// arguments: one it does not take, a missing one or one of the wrong
    /// kind is refused, saying what it takes.
    pub fn parse(name: &str, args: &Value) -> Result<Query, String> {
        let spec = QUERIES
            .iter()
            .find(|q| q.name == name.trim())
            .ok_or_else(|| {
                format!(
                    "There is no query called \"{}\". The queries are: {}; list describes them.",
                    name.trim(),
                    names()
                )
            })?;
        let empty = serde_json::Map::new();
        let obj = match args {
            Value::Null => &empty,
            Value::Object(m) => m,
            _ => {
                return Err(format!(
                    "{}'s arguments are an object: {}.",
                    spec.name,
                    takes(spec)
                ))
            }
        };
        if let Some(k) = obj
            .keys()
            .find(|k| !spec.args.iter().any(|a| a.name == k.as_str()))
        {
            return Err(format!(
                "{} does not take {k}; it takes {}.",
                spec.name,
                takes(spec)
            ));
        }
        let text = |key: &str| -> Result<Option<String>, String> {
            match obj.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
                Some(Value::String(s)) if s.len() > 255 => Err(format!(
                    "{}: {key} is longer than 255 characters.",
                    spec.name
                )),
                Some(Value::String(s)) => Ok(Some(s.trim().to_string())),
                Some(_) => Err(format!("{}: {key} is text.", spec.name)),
            }
        };
        let vlan = |key: &str| -> Result<Option<u16>, String> {
            let n = match obj.get(key) {
                None | Some(Value::Null) => return Ok(None),
                Some(Value::Number(n)) => n.as_u64(),
                Some(Value::String(s)) => s.trim().parse::<u64>().ok(),
                Some(_) => None,
            };
            match n {
                Some(n) if (1..=4094).contains(&n) => Ok(Some(n as u16)),
                _ => Err(format!(
                    "{}: {key} is a VLAN number from 1 to 4094.",
                    spec.name
                )),
            }
        };
        let needed = |v: Option<String>, key: &str| {
            v.ok_or_else(|| {
                format!(
                    "{} needs {key}: {}",
                    spec.name,
                    spec.args
                        .iter()
                        .find(|a| a.name == key)
                        .map(|a| a.about)
                        .unwrap_or("")
                )
            })
        };
        Ok(match spec.name {
            "locate" => Query::Locate {
                what: needed(text("what")?, "what")?,
            },
            "ports_in_vlan" => Query::PortsInVlan {
                vlan: vlan("vlan")?
                    .ok_or_else(|| "ports_in_vlan needs vlan: the VLAN, 1 to 4094.".to_string())?,
            },
            "trunk_vlan_not_on_far_side" => Query::TrunkVlanNotOnFarSide {
                vlan: vlan("vlan")?,
            },
            "who_routes" => Query::WhoRoutes {
                prefix: needed(text("prefix")?, "prefix")?,
                vrf: text("vrf")?,
            },
            "devices" => Query::Devices {
                filter: text("filter")?,
            },
            "neighbors_of" => Query::NeighborsOf {
                name: needed(text("name")?, "name")?,
            },
            "interfaces" => {
                let state = text("state")?.map(|s| s.to_ascii_lowercase());
                if let Some(s) = state.as_deref().filter(|s| !STATES.contains(s)) {
                    return Err(format!(
                        "interfaces: state is one of {}, not \"{s}\".",
                        STATES.join(", ")
                    ));
                }
                Query::Interfaces {
                    on: text("on")?,
                    state,
                }
            }
            _ => unreachable!("every query in QUERIES is parsed"),
        })
    }

    pub fn name(&self) -> &'static str {
        match self {
            Query::Locate { .. } => "locate",
            Query::PortsInVlan { .. } => "ports_in_vlan",
            Query::TrunkVlanNotOnFarSide { .. } => "trunk_vlan_not_on_far_side",
            Query::WhoRoutes { .. } => "who_routes",
            Query::Devices { .. } => "devices",
            Query::NeighborsOf { .. } => "neighbors_of",
            Query::Interfaces { .. } => "interfaces",
        }
    }
}

fn takes(spec: &QuerySpec) -> String {
    if spec.args.is_empty() {
        return "no arguments".into();
    }
    spec.args
        .iter()
        .map(|a| {
            format!(
                "{} ({}{})",
                a.name,
                a.kind,
                if a.required { "" } else { ", optional" }
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// One collection run, as a question reads it.
pub struct Run<'a> {
    pub id: &'a str,
    /// `live` or `import`, as the run was opened.
    pub source: &'a str,
    pub started_ms: i64,
    /// Each device's rows, each row with its command log line (`_seq`),
    /// the command as sent (`_cmd`) and its stored hash (`_h`) where the
    /// caller read them.
    pub devices: &'a [DeviceIn],
    /// The run's links, between devices by name.
    pub links: &'a [TopoLink],
    /// Why a table holds nothing for a device: (device id, table).
    pub coverage: &'a dyn Fn(&str, &str) -> Coverage,
}

/// One fact of an answer.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Fact {
    /// The device, by name.
    pub device: String,
    /// The fact in a sentence, naming the run and its time.
    pub says: String,
    pub fields: BTreeMap<String, String>,
    /// The rows it rests on.
    pub cites: Vec<Cite>,
    /// The port a thing was most likely plugged into (locate).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub likeliest: bool,
}

/// A table that holds nothing for a device in the question's scope, and why.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    pub device: String,
    pub table: String,
    pub says: String,
    pub coverage: Coverage,
}

/// A question's answer.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub query: String,
    pub run: String,
    pub run_source: String,
    pub run_started: String,
    pub run_started_ms: i64,
    /// What the facts' times are.
    pub times: String,
    pub facts: Vec<Fact>,
    pub coverage: Vec<Gap>,
    pub notes: Vec<String>,
    pub shown: usize,
    pub total: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more: Option<String>,
}

pub(crate) struct Dev<'a> {
    pub(crate) name: String,
    pub(crate) d: &'a DeviceIn,
}

pub(crate) struct Ctx<'a> {
    run: &'a Run<'a>,
    at_kind: AtKind,
    pub(crate) devs: Vec<Dev<'a>>,
    adapted: Adapted,
}

/// Up to ten of `all`, those sharing the longest start with `asked` first.
fn likest(asked: &str, all: impl IntoIterator<Item = String>) -> Vec<String> {
    let a = asked.trim().to_ascii_lowercase();
    let mut all: Vec<String> = all.into_iter().collect();
    all.sort();
    all.dedup();
    let shared = |n: &str| {
        a.chars()
            .zip(n.to_ascii_lowercase().chars())
            .take_while(|(x, y)| x == y)
            .count()
    };
    all.sort_by(|x, y| shared(y).cmp(&shared(x)).then_with(|| x.cmp(y)));
    all.truncate(10);
    all
}

impl<'a> Ctx<'a> {
    pub(crate) fn new(run: &'a Run<'a>) -> Ctx<'a> {
        let devs = run
            .devices
            .iter()
            .filter(|d| !d.tables.is_empty())
            .map(|d| Dev {
                name: device_name(d),
                d,
            })
            .collect();
        Ctx {
            run,
            at_kind: AtKind::of_source(run.source),
            devs,
            adapted: adapt(run.devices, run.links),
        }
    }

    fn dev(&self, name: &str) -> Option<&Dev<'a>> {
        let key = name_key(name);
        self.devs
            .iter()
            .find(|d| name_key(&d.name) == key)
            .or_else(|| {
                self.devs
                    .iter()
                    .find(|d| d.d.host == name.trim() || d.d.device_id == name.trim())
            })
    }

    /// The device `asked` names, or a refusal naming the devices it could be.
    fn named(&self, asked: &str, query: &str) -> Result<&Dev<'a>, String> {
        self.dev(asked).ok_or_else(|| {
            let names = likest(asked, self.devs.iter().map(|d| d.name.clone()));
            format!(
                "{query}: \"{}\" is not a device of run {}. It could be: {}.",
                asked.trim(),
                self.run.id,
                if names.is_empty() {
                    "none, the run collected no device".into()
                } else {
                    names.join(", ")
                }
            )
        })
    }

    fn at(&self, at: Option<i64>) -> Option<i64> {
        match self.at_kind {
            AtKind::Import => Some(self.run.started_ms),
            AtKind::Reply => at,
        }
    }

    /// The run as a sentence names it: by when it began. Its id is in the
    /// answer and in every handle, which is what looks it up.
    fn run_named(&self) -> String {
        format!("the run of {}", when(self.run.started_ms))
    }

    /// "in the run of X, read at T": where and when a fact was had.
    fn in_run(&self, at: Option<i64>) -> String {
        self.in_run_cited(self.at(at))
    }

    fn cite(
        &self,
        device_id: &str,
        table: &str,
        command: Option<String>,
        seq: Option<i64>,
        at: Option<i64>,
        hash: &str,
    ) -> Cite {
        Cite {
            run: self.run.id.to_string(),
            run_source: self.run.source.to_string(),
            device: device_id.to_string(),
            name: None,
            table: table.to_string(),
            command,
            seq: seq.filter(|s| *s > 0),
            at: self.at(at),
            at_kind: self.at_kind,
            handle: row_handle(self.run.id, device_id, seq, table, hash),
        }
    }

    fn cite_row(&self, dev: &Dev, table: &str, r: &Row) -> Cite {
        let command = r
            .columns
            .get("_cmd")
            .filter(|c| !c.trim().is_empty())
            .cloned();
        self.cite(
            &dev.d.device_id,
            table,
            command,
            r.extra.get("_seq").and_then(Value::as_i64),
            r.at,
            &hash_of(r),
        )
    }

    fn cite_source(&self, dev: &Dev, s: &Source) -> Cite {
        self.cite(
            &dev.d.device_id,
            &s.table,
            Some(s.command.clone()),
            s.seq,
            s.at,
            &s.hash,
        )
    }

    /// The adapted rows of `table` on `dev`, each with the cites of the
    /// run's rows it was read from.
    pub(crate) fn adapted_rows(
        &self,
        dev: &Dev,
        table: &str,
    ) -> Vec<(&BTreeMap<String, String>, Vec<Cite>)> {
        let rows = self
            .adapted
            .now
            .get(&dev.name)
            .and_then(|t| t.get(table))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let srcs = self
            .adapted
            .sources
            .get(&dev.name)
            .and_then(|t| t.get(table))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        rows.iter()
            .enumerate()
            .map(|(i, r)| {
                (
                    r,
                    srcs.get(i)
                        .map(|s| s.iter().map(|s| self.cite_source(dev, s)).collect())
                        .unwrap_or_default(),
                )
            })
            .collect()
    }

    /// For each of `devs`, each of `tables` it holds no row of, and why.
    fn gaps(&self, devs: &[&Dev], tables: &[&str]) -> Vec<Gap> {
        let mut out = Vec::new();
        for dev in devs {
            for t in tables {
                if dev.d.rows(t).is_empty() {
                    let coverage = (self.run.coverage)(&dev.d.device_id, t);
                    out.push(Gap {
                        device: dev.name.clone(),
                        table: t.to_string(),
                        says: coverage.says(),
                        coverage,
                    });
                }
            }
        }
        out
    }

    fn all(&self) -> Vec<&Dev<'a>> {
        self.devs.iter().collect()
    }
}

/// A question's facts, the tables in its scope that hold nothing and why,
/// and what else it says.
type Said = (Vec<Fact>, Vec<Gap>, Vec<String>);

fn fact(device: &str, says: String, fields: &[(&str, &str)], cites: Vec<Cite>) -> Fact {
    Fact {
        device: device.to_string(),
        says,
        fields: fields
            .iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        cites,
        likeliest: false,
    }
}

/// Who a port names on its far side: an LLDP or CDP neighbour.
struct Neighbour {
    name: String,
    /// The MACs its row is known by: its chassis id, or a name that is one.
    macs: BTreeSet<String>,
    /// It ends the network rather than carrying it on: a phone, a host.
    ends: bool,
}

/// The far end of a link the run draws on a port.
struct FarEnd {
    name: String,
    /// The run collected it.
    read: bool,
    /// The addresses its own tables have for it, those of every far end of
    /// the port: the thing asked for may be the device itself, whether or
    /// not it says so over LLDP or CDP.
    macs: BTreeSet<String>,
}

/// Where a port leads.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Leads {
    /// Nowhere the run knows of: the place for a thing to be plugged in.
    Nowhere,
    /// To something the run did not read and that may have the thing behind
    /// it: an unmanaged switch, a phone. The port is where it is for want of
    /// one nearer.
    Short(String),
    /// On to another device, over a cable, a bundle, a trunk or a tunnel: the
    /// thing is at the far side.
    On(String),
}

/// Where each port of a device leads: by the device's own tables (an LLDP or
/// CDP neighbour on it or on a member of the bundle it is, a trunk, a
/// tunnel), and by the links the run draws on it. A port goes by several
/// names in one device's replies, and each is looked up as the one its
/// interface table has.
pub(crate) struct Ports {
    names: PortNames,
    neighbours: BTreeMap<String, Vec<Neighbour>>,
    /// Port → the far end of the run's links on it.
    links: BTreeMap<String, FarEnd>,
    trunks: BTreeSet<String>,
    bundle_of: BTreeMap<String, String>,
}

/// Whether what a neighbour says it is ends the network: it is a phone,
/// whatever else a phone says of itself (`Host Phone Two-port Mac Relay` over
/// CDP, `B,T` over LLDP: it bridges for the one computer behind it), or every
/// capability is a host's or a station's. `T` beside `I` is CDP's own code
/// for an access point, which carries the network on.
fn ends_the_network(caps: &str) -> bool {
    let words: Vec<String> = caps
        .split([',', ' ', ';'])
        .map(|w| w.trim().to_ascii_lowercase())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |x: &str| words.iter().any(|w| w == x);
    if words.iter().any(|w| w.contains("phone")) || (has("t") && !has("i")) {
        return true;
    }
    !words.is_empty()
        && words
            .iter()
            .all(|w| w.contains("host") || w.contains("station") || w == "h" || w == "p")
}

impl Ports {
    pub(crate) fn of(ctx: &Ctx, dev: &Dev) -> Ports {
        let names = PortNames::of(dev.d);
        let key = |p: &str| port_as(&names, p);
        let mut neighbours: BTreeMap<String, Vec<Neighbour>> = BTreeMap::new();
        for r in dev.d.rows("neighbor") {
            let (Some(l), Some(rem)) = (r.get("local_if"), r.get("rem_sysname")) else {
                continue;
            };
            neighbours.entry(key(l)).or_default().push(Neighbour {
                name: rem.to_string(),
                macs: [Some(rem), r.get("rem_chassis_id")]
                    .into_iter()
                    .flatten()
                    .filter_map(mac_of)
                    .collect(),
                ends: r.get("rem_caps").is_some_and(ends_the_network),
            });
        }
        let me = name_key(&dev.name);
        let far_end = |n: &str| {
            let k = name_key(n);
            let there = || ctx.devs.iter().filter(|d| name_key(&d.name) == k);
            FarEnd {
                name: n.to_string(),
                read: there().next().is_some(),
                macs: there()
                    .flat_map(|d| {
                        let of = |table: &str, column: &'static str| {
                            d.d.rows(table)
                                .iter()
                                .filter_map(move |r| r.get(column).and_then(mac_of))
                        };
                        of("interface", "mac").chain(of("device", "base_mac"))
                    })
                    .collect(),
            }
        };
        let mut links: BTreeMap<String, FarEnd> = BTreeMap::new();
        for l in ctx.run.links {
            for (near, port, far) in [(&l.a, &l.a_port, &l.b), (&l.b, &l.b_port, &l.a)] {
                if name_key(near) != me || port.trim().is_empty() || name_key(far) == me {
                    continue;
                }
                let mut far = far_end(far);
                match links.entry(key(port)) {
                    Entry::Vacant(at) => {
                        at.insert(far);
                    }
                    Entry::Occupied(mut at) => {
                        let at = at.get_mut();
                        if far.read && !at.read {
                            std::mem::swap(at, &mut far);
                        }
                        at.macs.append(&mut far.macs);
                    }
                }
            }
        }
        let mut trunks: BTreeSet<String> = dev
            .d
            .rows("trunk")
            .iter()
            .filter_map(|r| r.get("interface"))
            .map(key)
            .collect();
        for (r, _) in ctx.adapted_rows(dev, "switchport") {
            if r.get("mode")
                .is_some_and(|m| m.to_ascii_lowercase().contains("trunk"))
            {
                trunks.insert(key(&r["port"]));
            }
        }
        let bundle_of = bundles(dev.d)
            .into_iter()
            .map(|(m, b)| (key(&m), key(&b)))
            .collect();
        Ports {
            neighbours,
            links,
            trunks,
            bundle_of,
            names,
        }
    }

    /// Where the port leads for a thing of this MAC: a neighbour that is the
    /// thing itself says it is plugged in there, and so does a link the run
    /// draws to it.
    pub(crate) fn leads(&self, port: &str, mac: &str) -> Leads {
        if is_tunnel_port(port) {
            return Leads::On("a tunnel to another switch".into());
        }
        let p = port_as(&self.names, port);
        // The port itself, then the members of the bundle it is, then the
        // rest of the bundle it is in.
        let members = self
            .bundle_of
            .iter()
            .filter(|(_, b)| **b == p)
            .map(|(m, _)| (m, "a bundle to"));
        let beside = self.bundle_of.get(&p).into_iter().flat_map(|b| {
            std::iter::once((b, "a member of a bundle to")).chain(
                self.bundle_of
                    .iter()
                    .filter(move |(_, x)| *x == b)
                    .map(|(m, _)| (m, "a member of a bundle to")),
            )
        });
        let mut short = None;
        for (q, how) in std::iter::once((&p, "")).chain(members).chain(beside) {
            let link = self.links.get(q);
            if link.is_some_and(|far| far.macs.contains(mac)) {
                return Leads::Nowhere;
            }
            for n in self.neighbours.get(q).into_iter().flatten() {
                if n.macs.contains(mac) {
                    return Leads::Nowhere;
                }
                let why = match how {
                    "" => format!("{} is an LLDP or CDP neighbour on it", n.name),
                    how => format!("{how} {}", n.name),
                };
                if !n.ends {
                    return Leads::On(why);
                }
                short.get_or_insert(why);
            }
            if let Some(FarEnd {
                name: far, read, ..
            }) = link
            {
                if *read {
                    return Leads::On(format!("the run draws a link to {far} on it"));
                }
                short.get_or_insert_with(|| format!("the run draws a link to {far} on it"));
            }
        }
        if let Some(why) = short {
            return Leads::Short(why);
        }
        if self.trunks.contains(&p) {
            return Leads::On("a trunk".into());
        }
        Leads::Nowhere
    }

    /// Whether a thing may be plugged into the port itself.
    pub(crate) fn takes(&self, port: &str, mac: &str) -> bool {
        !matches!(self.leads(port, mac), Leads::On(_))
    }
}

/// A port under the one name its device's interface table has for it.
fn port_as(names: &PortNames, port: &str) -> String {
    canon_port(&names.named(port).unwrap_or_else(|| port.to_string()))
}

/// Not a port a thing is plugged into: the switch itself.
pub(crate) fn not_a_port(port: &str) -> bool {
    matches!(
        port.trim().to_ascii_lowercase().as_str(),
        "" | "cpu" | "router" | "switch" | "drop" | "sup-eth1" | "self"
    )
}

fn same_ip(cell: &str, asked: IpAddr) -> bool {
    cell.split('/')
        .next()
        .and_then(|a| a.trim().parse::<IpAddr>().ok())
        == Some(asked)
}

fn locate(ctx: &Ctx, what: &str) -> Said {
    if let Some(m) = mac_of(what) {
        let (facts, notes) = locate_mac(ctx, &m, what);
        return (facts, ctx.gaps(&ctx.all(), &["mac_table"]), notes);
    }
    if let Ok(ip) = what
        .split('/')
        .next()
        .unwrap_or("")
        .trim()
        .parse::<IpAddr>()
    {
        return locate_ip(ctx, ip);
    }
    locate_name(ctx, what)
}

fn locate_mac(ctx: &Ctx, mac: &str, asked: &str) -> (Vec<Fact>, Vec<String>) {
    // A port it may be plugged into, with whether something not read is on it
    // and how many MACs were learned there: the one that leads nowhere, with
    // the fewest others, is its own, and the rest are on the way to it.
    let mut edge: Vec<((bool, usize), Fact)> = Vec::new();
    let (mut onward, mut other): (Vec<Fact>, Vec<Fact>) = (Vec::new(), Vec::new());
    for dev in &ctx.devs {
        let ports = Ports::of(ctx, dev);
        for r in dev
            .d
            .rows("mac_table")
            .iter()
            .filter(|r| r.get("mac").and_then(mac_of).as_deref() == Some(mac))
        {
            let port = r.get("interface").unwrap_or("");
            let vlan = r.get("vlan").unwrap_or("");
            let in_vlan = if vlan.is_empty() {
                String::new()
            } else {
                format!(" in VLAN {vlan}")
            };
            let cite = ctx.cite_row(dev, "mac_table", r);
            // The same entry listed by a second command is one fact with two cites.
            let same = |f: &&mut Fact| {
                f.device == dev.name
                    && f.cites.iter().any(|c| c.table == "mac_table")
                    && f.fields
                        .get("port")
                        .is_some_and(|p| canon_port(p) == canon_port(port))
                    && f.fields.get("vlan").map(String::as_str).unwrap_or("") == vlan
            };
            if let Some(f) = edge
                .iter_mut()
                .map(|(_, f)| f)
                .chain(onward.iter_mut())
                .chain(other.iter_mut())
                .find(same)
            {
                if !f.cites.iter().any(|c| c.handle == cite.handle) {
                    f.cites.push(cite);
                }
                continue;
            }
            let said = ctx.in_run(r.at);
            if not_a_port(port) {
                let f = fact(
                    &dev.name,
                    format!(
                        "{asked} is {}'s own address{in_vlan} ({port}), seen {said}",
                        dev.name
                    ),
                    &[
                        ("mac", r.get("mac").unwrap_or("")),
                        ("port", port),
                        ("vlan", vlan),
                    ],
                    vec![cite],
                );
                other.push(f);
                continue;
            }
            let fields = [
                ("mac", r.get("mac").unwrap_or("")),
                ("port", port),
                ("vlan", vlan),
                ("type", r.get("type").unwrap_or("")),
            ];
            let seen = format!("{asked} was seen on {} {port}{in_vlan} {said}", dev.name);
            let (short, says) = match ports.leads(port, mac) {
                Leads::On(why) => {
                    let mut f = fact(
                        &dev.name,
                        format!("{seen}; that port leads on: {why}"),
                        &fields,
                        vec![cite],
                    );
                    f.fields.insert("leads".into(), why);
                    onward.push(f);
                    continue;
                }
                Leads::Short(why) => (
                    true,
                    format!("{seen}; what is on that port was not read: {why}"),
                ),
                Leads::Nowhere => (
                    false,
                    format!("{seen}; that port leads to no other device the run knows of"),
                ),
            };
            let here = canon_port(port);
            let beside: BTreeSet<String> = dev
                .d
                .rows("mac_table")
                .iter()
                .filter(|r| r.get("interface").map(canon_port).as_deref() == Some(here.as_str()))
                .filter_map(|r| r.get("mac").and_then(mac_of))
                .collect();
            edge.push((
                (short, beside.len()),
                fact(&dev.name, says, &fields, vec![cite]),
            ));
        }
        for r in dev
            .d
            .rows("endpoint")
            .iter()
            .filter(|r| r.get("mac").and_then(mac_of).as_deref() == Some(mac))
        {
            let (sw, port) = (r.get("switch").unwrap_or(""), r.get("port").unwrap_or(""));
            let place = [sw, port]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(" ");
            other.push(fact(
                &dev.name,
                format!(
                    "{} recorded {asked}{}{} {}",
                    dev.name,
                    if place.is_empty() {
                        String::new()
                    } else {
                        format!(" on {place}")
                    },
                    r.get("ip")
                        .map(|ip| format!(" as {ip}"))
                        .unwrap_or_default(),
                    ctx.in_run(r.at)
                ),
                &[
                    ("mac", r.get("mac").unwrap_or("")),
                    ("ip", r.get("ip").unwrap_or("")),
                    ("switch", sw),
                    ("port", port),
                    ("vlan", r.get("vlan").unwrap_or("")),
                    ("seenVia", r.get("seen_via").unwrap_or("")),
                ],
                vec![ctx.cite_row(dev, "endpoint", r)],
            ));
        }
        for r in dev
            .d
            .rows("arp")
            .iter()
            .filter(|r| r.get("mac").and_then(mac_of).as_deref() == Some(mac))
        {
            let ip = r.get("ip").unwrap_or("");
            other.push(fact(
                &dev.name,
                format!(
                    "{} resolved {ip} to {asked} on {} {}",
                    dev.name,
                    r.get("interface").unwrap_or("?"),
                    ctx.in_run(r.at)
                ),
                &[
                    ("ip", ip),
                    ("mac", r.get("mac").unwrap_or("")),
                    ("interface", r.get("interface").unwrap_or("")),
                    ("vrf", r.get("vrf").unwrap_or("")),
                ],
                vec![ctx.cite_row(dev, "arp", r)],
            ));
        }
    }
    let mut notes = Vec::new();
    edge.sort_by_key(|(rank, _)| *rank);
    let first = edge.first().map(|(rank, _)| *rank);
    // One port is one place, in however many VLANs it learned the address: a
    // phone's is in the data VLAN and in the voice one.
    let place = |f: &Fact| {
        let port = f.fields.get("port").map(String::as_str).unwrap_or("");
        (f.device.clone(), canon_port(port))
    };
    let alike = edge
        .iter()
        .filter(|(r, _)| Some(*r) == first)
        .map(|(_, f)| place(f))
        .collect::<BTreeSet<_>>()
        .len();
    let ports = edge
        .iter()
        .map(|(_, f)| place(f))
        .collect::<BTreeSet<_>>()
        .len();
    match (alike, onward.len()) {
        (0, 0) => notes.push(format!("No MAC table of {} holds {asked}.", ctx.run_named())),
        (0, _) => notes.push("Every port it was seen on leads on to another device (a trunk, a bundle, a tunnel or a port with a neighbour or a link on it), so none is called the likeliest: the switch it is plugged into may not have been collected.".into()),
        (1, _) => {
            let at = place(&edge[0].1);
            for (_, f) in edge.iter_mut().filter(|(_, f)| place(f) == at) {
                f.likeliest = true;
            }
            let why = match (first.is_some_and(|(short, _)| short), ports) {
                (true, _) => "it is the nearest port the run read, and what is on it was not read",
                (false, 1) => "it leads to no other device the run knows of",
                (false, _) => "of the ports that lead to no other device the run knows of, it has the fewest others on it",
            };
            let f = &edge[0].1;
            notes.push(format!("{} {} is the likeliest port: {why}. A MAC table says where frames from it were last seen when the run collected, not where it is now.", f.device, f.fields.get("port").map(String::as_str).unwrap_or("")));
        }
        (_, _) => notes.push("It was seen on more than one port that leads nowhere the run knows of, and nothing tells them apart, so none is called the likeliest: it may have moved between the devices' answers, or sit behind a switch the run did not collect.".into()),
    }
    let mut edge: Vec<Fact> = edge.into_iter().map(|(_, f)| f).collect();
    edge.extend(onward);
    edge.extend(other);
    (edge, notes)
}

fn locate_ip(ctx: &Ctx, ip: IpAddr) -> Said {
    let mut facts = Vec::new();
    let mut macs: Vec<String> = Vec::new();
    for dev in &ctx.devs {
        for r in dev
            .d
            .rows("ip_address")
            .iter()
            .filter(|r| r.get("ip").is_some_and(|c| same_ip(c, ip)))
        {
            facts.push(fact(
                &dev.name,
                format!(
                    "{ip} is an address of {} {} {}",
                    dev.name,
                    r.get("interface").unwrap_or("?"),
                    ctx.in_run(r.at)
                ),
                &[
                    ("ip", r.get("ip").unwrap_or("")),
                    ("interface", r.get("interface").unwrap_or("")),
                    ("prefixLength", r.get("prefixlen").unwrap_or("")),
                    ("vrf", r.get("vrf").unwrap_or("")),
                ],
                vec![ctx.cite_row(dev, "ip_address", r)],
            ));
        }
        for r in dev
            .d
            .rows("arp")
            .iter()
            .filter(|r| r.get("ip").is_some_and(|c| same_ip(c, ip)))
        {
            let mac = r.get("mac").unwrap_or("");
            if let Some(m) = mac_of(mac).filter(|m| !macs.iter().any(|x| x == m)) {
                macs.push(m);
            }
            facts.push(fact(
                &dev.name,
                format!(
                    "{} resolved {ip} to {mac} on {} {}",
                    dev.name,
                    r.get("interface").unwrap_or("?"),
                    ctx.in_run(r.at)
                ),
                &[
                    ("ip", r.get("ip").unwrap_or("")),
                    ("mac", mac),
                    ("interface", r.get("interface").unwrap_or("")),
                    ("vrf", r.get("vrf").unwrap_or("")),
                ],
                vec![ctx.cite_row(dev, "arp", r)],
            ));
        }
        for r in dev
            .d
            .rows("endpoint")
            .iter()
            .filter(|r| r.get("ip").is_some_and(|c| same_ip(c, ip)))
        {
            if let Some(m) = r
                .get("mac")
                .and_then(mac_of)
                .filter(|m| !macs.iter().any(|x| x == m))
            {
                macs.push(m);
            }
        }
    }
    let mut notes = Vec::new();
    for m in &macs {
        let (found, said) = locate_mac(ctx, m, &format!("{ip} ({})", dotted(m)));
        // The ARP entries are listed once, above.
        facts.extend(
            found
                .into_iter()
                .filter(|f| f.cites.iter().all(|c| c.table != "arp")),
        );
        notes.extend(said);
    }
    if facts.is_empty() {
        notes.push(format!(
            "No address, ARP entry or endpoint of {} is {ip}.",
            ctx.run_named()
        ));
    } else if macs.is_empty()
        && !facts
            .iter()
            .any(|f| f.cites.iter().any(|c| c.table == "ip_address"))
    {
        notes.push(format!(
            "No ARP entry of {} resolves {ip} to a MAC, so no port can be named.",
            ctx.run_named()
        ));
    }
    (facts, ctx.gaps(&ctx.all(), &["arp", "mac_table"]), notes)
}

/// A MAC of twelve hex digits written as Cisco does.
fn dotted(m: &str) -> String {
    if m.len() == 12 {
        format!("{}.{}.{}", &m[0..4], &m[4..8], &m[8..12])
    } else {
        m.to_string()
    }
}

fn locate_name(ctx: &Ctx, what: &str) -> Said {
    let key = name_key(what);
    let mut facts = Vec::new();
    let matches = |n: &str| {
        let k = name_key(n);
        !k.is_empty() && (k == key || (key.len() >= 2 && k.contains(&key)))
    };
    for dev in &ctx.devs {
        if matches(&dev.name) {
            let cites: Vec<Cite> = dev
                .d
                .rows("device")
                .iter()
                .take(1)
                .map(|r| ctx.cite_row(dev, "device", r))
                .collect();
            let at = dev.d.rows("device").first().and_then(|r| r.at);
            facts.push(fact(
                &dev.name,
                format!(
                    "{} is a device the run collected, reached at {} {}",
                    dev.name,
                    dev.d.host,
                    ctx.in_run(at)
                ),
                &[
                    ("name", &dev.name),
                    ("host", &dev.d.host),
                    ("os", dev.d.os.as_deref().unwrap_or("")),
                ],
                cites,
            ));
        }
    }
    for dev in &ctx.devs {
        for r in dev
            .d
            .rows("neighbor")
            .iter()
            .filter(|r| r.get("rem_sysname").is_some_and(matches))
        {
            let rem = r.get("rem_sysname").unwrap_or("");
            facts.push(fact(
                &dev.name,
                format!(
                    "{} saw {rem} on {} (its port {}) {}",
                    dev.name,
                    r.get("local_if").unwrap_or("?"),
                    r.get("rem_port_id").unwrap_or("?"),
                    ctx.in_run(r.at)
                ),
                &[
                    ("remote", rem),
                    ("localPort", r.get("local_if").unwrap_or("")),
                    ("remotePort", r.get("rem_port_id").unwrap_or("")),
                    ("protocol", r.get("proto").unwrap_or("")),
                    ("address", r.get("rem_mgmt_ip").unwrap_or("")),
                ],
                vec![ctx.cite_row(dev, "neighbor", r)],
            ));
        }
        for r in dev
            .d
            .rows("ap")
            .iter()
            .filter(|r| r.get("ap_name").is_some_and(matches))
        {
            let ap = r.get("ap_name").unwrap_or("");
            facts.push(fact(
                &dev.name,
                format!(
                    "{} lists the access point {ap}{} {}",
                    dev.name,
                    r.get("state")
                        .map(|s| format!(" ({s})"))
                        .unwrap_or_default(),
                    ctx.in_run(r.at)
                ),
                &[
                    ("ap", ap),
                    ("address", r.get("ap_ip").unwrap_or("")),
                    ("switch", r.get("nbr_switch").unwrap_or("")),
                    ("port", r.get("nbr_port").unwrap_or("")),
                ],
                vec![ctx.cite_row(dev, "ap", r)],
            ));
        }
    }
    let mut notes = Vec::new();
    if facts.is_empty() {
        notes.push(format!(
            "No device, neighbour or access point of {} is called \"{}\".",
            ctx.run_named(),
            what.trim()
        ));
    }
    (facts, ctx.gaps(&ctx.all(), &["neighbor"]), notes)
}

/// Every VLAN the run holds anywhere: in a VLAN table, as a port's access
/// VLAN, or listed by a trunk (a trunk that allows them all names none).
fn vlans_known(ctx: &Ctx) -> BTreeSet<u16> {
    let mut out = BTreeSet::new();
    for dev in &ctx.devs {
        out.extend(
            dev.d
                .rows("vlan")
                .iter()
                .filter_map(|r| r.get("vlan_id"))
                .filter_map(|v| v.trim().parse::<u16>().ok()),
        );
        for (r, _) in ctx.adapted_rows(dev, "switchport") {
            out.extend(
                r.get("access_vlan")
                    .and_then(|v| v.trim().parse::<u16>().ok()),
            );
            let allowed = vlan_set(r.get("allowed").map(String::as_str).unwrap_or(""));
            if allowed.len() < 4094 {
                out.extend(allowed);
            }
        }
    }
    out
}

fn vlan_refused(ctx: &Ctx, query: &str, vlan: u16) -> String {
    let mut known: Vec<u16> = vlans_known(ctx).into_iter().collect();
    known.sort_by_key(|v| (v.abs_diff(vlan), *v));
    known.truncate(20);
    known.sort();
    let list = if known.is_empty() {
        "none".to_string()
    } else {
        known
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!("{query}: VLAN {vlan} is in no VLAN table, trunk or port of run {}. The run holds VLANs {list}.", ctx.run.id)
}

fn ports_in_vlan(ctx: &Ctx, vlan: u16) -> Result<Said, String> {
    if !vlans_known(ctx).contains(&vlan) {
        return Err(vlan_refused(ctx, "ports_in_vlan", vlan));
    }
    let v = vlan.to_string();
    let mut facts = Vec::new();
    for dev in &ctx.devs {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (r, cites) in ctx.adapted_rows(dev, "switchport") {
            let port = r.get("port").map(String::as_str).unwrap_or("");
            let mode = r.get("mode").map(String::as_str).unwrap_or("");
            let allowed = r.get("allowed").map(String::as_str).unwrap_or("");
            let native = r.get("native").map(String::as_str).unwrap_or("");
            let at = cites.first().and_then(|c| c.at);
            let said = ctx.in_run_cited(at);
            if mode.to_ascii_lowercase().contains("trunk") {
                if vlan_set(allowed).contains(&vlan) {
                    seen.insert(canon_port(port));
                    let n = if native == v { ", its native VLAN" } else { "" };
                    facts.push(fact(
                        &dev.name,
                        format!(
                            "{} {port} trunks VLAN {v}{n} (allowed {allowed}) {said}",
                            dev.name
                        ),
                        &[
                            ("port", port),
                            ("mode", "trunk"),
                            ("allowed", allowed),
                            ("native", native),
                        ],
                        cites,
                    ));
                }
            } else if r.get("access_vlan").is_some_and(|a| a.trim() == v) {
                seen.insert(canon_port(port));
                facts.push(fact(
                    &dev.name,
                    format!("{} {port} is an access port in VLAN {v} {said}", dev.name),
                    &[("port", port), ("mode", "access"), ("vlan", &v)],
                    cites,
                ));
            }
        }
        for (r, cites) in ctx.adapted_rows(dev, "interfaces") {
            let port = r.get("port").map(String::as_str).unwrap_or("");
            if r.get("vlan").is_some_and(|x| x.trim() == v) && seen.insert(canon_port(port)) {
                let status = r.get("status").map(String::as_str).unwrap_or("");
                let said = ctx.in_run_cited(cites.first().and_then(|c| c.at));
                facts.push(fact(
                    &dev.name,
                    format!(
                        "{} {port} is in VLAN {v}{} {said}",
                        dev.name,
                        if status.is_empty() {
                            String::new()
                        } else {
                            format!(", {status}")
                        }
                    ),
                    &[("port", port), ("vlan", &v), ("status", status)],
                    cites,
                ));
            }
        }
        for r in dev
            .d
            .rows("vlan")
            .iter()
            .filter(|r| r.get("vlan_id").is_some_and(|x| x.trim() == v))
        {
            for port in r.list("ports") {
                if seen.insert(canon_port(&port)) {
                    facts.push(fact(
                        &dev.name,
                        format!(
                            "{}'s VLAN table lists {port} in VLAN {v} {}",
                            dev.name,
                            ctx.in_run(r.at)
                        ),
                        &[
                            ("port", &port),
                            ("vlan", &v),
                            ("name", r.get("name").unwrap_or("")),
                        ],
                        vec![ctx.cite_row(dev, "vlan", r)],
                    ));
                }
            }
        }
    }
    let notes = if facts.is_empty() {
        vec![format!("VLAN {v} is known to {}, and no port of it was found in any device's switchport, interface or VLAN table.", ctx.run_named())]
    } else {
        Vec::new()
    };
    Ok((facts, ctx.gaps(&ctx.all(), &["interface", "vlan"]), notes))
}

impl Ctx<'_> {
    /// `in_run` for a time a cite already carries (an import's is its time).
    fn in_run_cited(&self, at: Option<i64>) -> String {
        match (at, self.at_kind) {
            (Some(ms), AtKind::Reply) => format!("in {}, read at {}", self.run_named(), when(ms)),
            // An import's one time is both when the run began and its files'.
            (Some(ms), AtKind::Import) => format!("in the run from files imported {}", when(ms)),
            (None, _) => format!("in {} (no time recorded)", self.run_named()),
        }
    }
}

const TRUNK_CHECK: &str = "x.trunk_vlan_mismatch";

fn trunk_vlan_not_on_far_side(ctx: &Ctx, vlan: Option<u16>) -> Result<Said, String> {
    if let Some(v) = vlan.filter(|v| !vlans_known(ctx).contains(v)) {
        return Err(vlan_refused(ctx, "trunk_vlan_not_on_far_side", v));
    }
    let analysed = analyse(
        &corelens_diagnose::Library::embedded().analyses,
        &ctx.adapted,
        None,
    );
    let mut facts = Vec::new();
    for f in analysed.findings.iter().filter(|f| {
        f.check == TRUNK_CHECK
            && vlan.is_none_or(|v| f.fields.get("vlan").is_some_and(|x| *x == v.to_string()))
    }) {
        let mut cites = Vec::new();
        for (device, port) in [
            (Some(&f.device), f.fields.get("port")),
            (f.fields.get("peer"), f.fields.get("peer_port")),
        ] {
            let (Some(device), Some(port)) = (device, port) else {
                continue;
            };
            let Some(dev) = ctx.dev(device) else { continue };
            if let Some((_, c)) = ctx
                .adapted_rows(dev, "switchport")
                .into_iter()
                .find(|(r, _)| {
                    r.get("port")
                        .is_some_and(|p| canon_port(p) == canon_port(port))
                })
            {
                cites.extend(c);
            }
        }
        let at = cites.first().and_then(|c| c.at);
        let fields: Vec<(&str, &str)> = f
            .fields
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        facts.push(fact(
            &f.device,
            format!("{} {}", f.says.trim_end_matches('.'), ctx.in_run_cited(at)),
            &fields,
            cites,
        ));
    }
    let mut notes = Vec::new();
    match analysed.outcome(TRUNK_CHECK).map(|o| &o.state) {
        Some(State::NotAvailable { reason }) => notes.push(reason.clone()),
        Some(State::NothingToCompare) => notes.push(format!("No trunk of {} has both its ends collected, so none could be compared.", ctx.run_named())),
        Some(State::Passed { says }) if facts.is_empty() || vlan.is_some() => notes.push(format!("The allowed lists at both ends of every trunk whose two ends the run collected were compared{}: {says}", vlan.map(|v| format!(" for VLAN {v}")).unwrap_or_default())),
        Some(State::Found { .. }) if facts.is_empty() => notes.push(format!("The allowed lists at both ends of every trunk whose two ends the run collected were compared; none lacks VLAN {} at one end.", vlan.unwrap_or_default())),
        _ => notes.push("The allowed lists at both ends of every trunk whose two ends the run collected were compared.".into()),
    }
    Ok((facts, ctx.gaps(&ctx.all(), &["trunk", "vlan"]), notes))
}

/// A VRF's name as a route table keys it: the global table under every
/// spelling vendors give it is `default`.
fn vrf_key(v: Option<&str>) -> String {
    let v = v.map(str::trim).unwrap_or("");
    match v.to_ascii_lowercase().as_str() {
        "" | "default" | "global" | "inet.0" | "master" | "main" | "-" | "n/a" => "default".into(),
        _ => v.to_string(),
    }
}

fn bits(a: IpAddr) -> (u8, u128) {
    match a {
        IpAddr::V4(a) => (4, u128::from(u32::from(a)) << 96),
        IpAddr::V6(a) => (6, u128::from(a)),
    }
}

/// Whether `net/len` holds `addr/alen`.
fn holds(net: IpAddr, len: u8, addr: IpAddr, alen: u8) -> bool {
    let ((fn_, bn), (fa, ba)) = (bits(net), bits(addr));
    let max = if fn_ == 4 { 32 } else { 128 };
    if fn_ != fa || len > max || len > alen {
        return false;
    }
    let len = u32::from(len);
    let mask = if len == 0 {
        0
    } else {
        u128::MAX << (128 - len)
    };
    bn & mask == ba & mask
}

fn who_routes(ctx: &Ctx, prefix: &str, vrf: Option<&str>) -> Result<Said, String> {
    let (addr, len) = split_prefix(prefix, None);
    let addr: IpAddr = addr.parse().map_err(|_| format!("who_routes needs an address or a prefix such as 10.30.0.5 or 10.30.0.0/24, not \"{}\".", prefix.trim()))?;
    let max = if addr.is_ipv4() { 32 } else { 128 };
    let alen = len.unwrap_or(max);
    if alen > max {
        return Err(format!(
            "who_routes: /{alen} is longer than an address of that family."
        ));
    }
    let want = vrf_key(vrf);
    let vrfs: BTreeSet<String> = ctx
        .devs
        .iter()
        .flat_map(|d| d.d.rows("route").iter().map(|r| vrf_key(r.get("vrf"))))
        .collect();
    if vrf.is_some() && !vrfs.contains(&want) {
        let names = likest(&want, vrfs.iter().cloned());
        return Err(format!(
            "who_routes: no route of run {} is in VRF \"{want}\". Its routes are in: {}.",
            ctx.run.id,
            if names.is_empty() {
                "none, the run holds no route".into()
            } else {
                names.join(", ")
            }
        ));
    }
    let asked = match len {
        Some(l) => format!("{addr}/{l}"),
        None => addr.to_string(),
    };
    let in_vrf = if want == "default" {
        String::new()
    } else {
        format!(" in VRF {want}")
    };
    let mut facts = Vec::new();
    let mut none: Vec<String> = Vec::new();
    for dev in &ctx.devs {
        let routes: Vec<&Row> = dev
            .d
            .rows("route")
            .iter()
            .filter(|r| vrf_key(r.get("vrf")) == want)
            .collect();
        if routes.is_empty() {
            continue;
        }
        let matched: Vec<(u8, IpAddr, &Row)> = routes
            .iter()
            .filter_map(|r| {
                let (net, l) = split_prefix(r.get("prefix")?, r.get("mask"));
                let net: IpAddr = net.parse().ok()?;
                let l = l.unwrap_or(if net.is_ipv4() { 32 } else { 128 });
                holds(net, l, addr, alen).then_some((l, net, *r))
            })
            .collect();
        let Some(best) = matched.iter().map(|(l, ..)| *l).max() else {
            none.push(dev.name.clone());
            continue;
        };
        let ecmp = matched.iter().filter(|(l, ..)| *l == best).count();
        for (l, net, r) in matched.into_iter().filter(|(l, ..)| *l == best) {
            let proto = r.get("proto").unwrap_or("");
            let nh = r.get("next_hop").unwrap_or("");
            let out = r.get("interface").unwrap_or("");
            let mut how: Vec<String> = Vec::new();
            if !proto.is_empty() {
                how.push(proto.to_string());
            }
            if !nh.is_empty() {
                how.push(format!("via {nh}"));
            }
            if !out.is_empty() {
                how.push(format!("out {out}"));
            }
            let route = format!("{net}/{l}");
            let equal = if ecmp > 1 {
                format!(", one of {ecmp} equal-cost routes")
            } else {
                String::new()
            };
            facts.push(fact(
                &dev.name,
                format!(
                    "{} routes {asked}{in_vrf} by {route}{}{equal} {}",
                    dev.name,
                    if how.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", how.join(", "))
                    },
                    ctx.in_run(r.at)
                ),
                &[
                    ("route", &route),
                    ("protocol", proto),
                    ("nextHop", nh),
                    ("interface", out),
                    ("vrf", &want),
                    ("distance", r.get("ad").unwrap_or("")),
                    ("metric", r.get("metric").unwrap_or("")),
                ],
                vec![ctx.cite_row(dev, "route", r)],
            ));
        }
    }
    let mut notes = Vec::new();
    if !none.is_empty() {
        notes.push(format!(
            "No route{in_vrf} to {asked}, not even a default route, on: {}.",
            none.join(", ")
        ));
    }
    Ok((facts, ctx.gaps(&ctx.all(), &["route"]), notes))
}

fn devices(ctx: &Ctx, filter: Option<&str>) -> Said {
    let want = filter.map(str::to_ascii_lowercase);
    let mut facts = Vec::new();
    let mut scope = Vec::new();
    for dev in &ctx.devs {
        let row = dev.d.rows("device").first();
        let col = |c: &str| row.and_then(|r| r.get(c)).unwrap_or("").to_string();
        let (model, serial, version) = (col("model"), col("serial"), col("os_version"));
        let os = dev.d.os.clone().unwrap_or_default();
        let role = dev.d.role.clone().unwrap_or_default();
        let hay = [&dev.name, &dev.d.host, &os, &role, &model, &serial];
        if want
            .as_deref()
            .is_some_and(|w| !hay.iter().any(|h| h.to_ascii_lowercase().contains(w)))
        {
            continue;
        }
        scope.push(dev);
        let what: Vec<&str> = [os.as_str(), model.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        facts.push(fact(
            &dev.name,
            format!(
                "{}{} was reached at {} {}",
                dev.name,
                if what.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", what.join(", "))
                },
                dev.d.host,
                ctx.in_run(row.and_then(|r| r.at))
            ),
            &[
                ("name", &dev.name),
                ("host", &dev.d.host),
                ("os", &os),
                ("role", &role),
                ("model", &model),
                ("serial", &serial),
                ("version", &version),
            ],
            row.map(|r| vec![ctx.cite_row(dev, "device", r)])
                .unwrap_or_default(),
        ));
    }
    let notes = match (&want, facts.is_empty()) {
        (Some(w), true) => vec![format!(
            "No device of {} has \"{w}\" in its name, address, platform, role, model or serial.",
            ctx.run_named()
        )],
        _ => Vec::new(),
    };
    (facts, ctx.gaps(&scope, &["device"]), notes)
}

fn neighbors_of(ctx: &Ctx, name: &str) -> Result<Said, String> {
    let dev = ctx.named(name, "neighbors_of")?;
    let facts = dev
        .d
        .rows("neighbor")
        .iter()
        .map(|r| {
            let rem = r
                .get("rem_sysname")
                .or_else(|| r.get("rem_chassis_id"))
                .unwrap_or("?");
            let proto = r.get("proto").unwrap_or("");
            fact(
                &dev.name,
                format!(
                    "{} saw {rem} on {} (its port {}){} {}",
                    dev.name,
                    r.get("local_if").unwrap_or("?"),
                    r.get("rem_port_id").unwrap_or("?"),
                    if proto.is_empty() {
                        String::new()
                    } else {
                        format!(" over {}", proto.to_ascii_uppercase())
                    },
                    ctx.in_run(r.at)
                ),
                &[
                    ("localPort", r.get("local_if").unwrap_or("")),
                    ("remote", rem),
                    ("remotePort", r.get("rem_port_id").unwrap_or("")),
                    ("protocol", proto),
                    ("address", r.get("rem_mgmt_ip").unwrap_or("")),
                    ("platform", r.get("rem_platform").unwrap_or("")),
                ],
                vec![ctx.cite_row(dev, "neighbor", r)],
            )
        })
        .collect();
    Ok((facts, ctx.gaps(&[dev], &["neighbor"]), Vec::new()))
}

fn interfaces(ctx: &Ctx, on: Option<&str>, state: Option<&str>) -> Result<Said, String> {
    let scope: Vec<&Dev> = match on {
        Some(n) => vec![ctx.named(n, "interfaces")?],
        None => ctx.all(),
    };
    let mut facts = Vec::new();
    for dev in &scope {
        for (r, cites) in ctx.adapted_rows(dev, "interfaces") {
            let status = r.get("status").map(String::as_str).unwrap_or("");
            if state.is_some_and(|s| s != status) {
                continue;
            }
            let port = r.get("port").map(String::as_str).unwrap_or("");
            let said = ctx.in_run_cited(cites.first().and_then(|c| c.at));
            let is = if status.is_empty() {
                "reported with no state".to_string()
            } else {
                format!("is {status}")
            };
            let g = |k: &str| r.get(k).map(String::as_str).unwrap_or("");
            facts.push(fact(
                &dev.name,
                format!("{} {port} {is} {said}", dev.name),
                &[
                    ("port", port),
                    ("status", status),
                    ("vlan", g("vlan")),
                    ("speed", g("speed")),
                    ("duplex", g("duplex")),
                    ("description", g("description")),
                ],
                cites,
            ));
        }
    }
    Ok((facts, ctx.gaps(&scope, &["interface"]), Vec::new()))
}

/// `query` asked of `run`: at most [`MAX_FACTS`] facts, the rest counted.
pub fn ask(run: &Run<'_>, query: &Query) -> Result<Answer, String> {
    let mut a = ask_all(run, query)?;
    if a.total > MAX_FACTS {
        a.facts.truncate(MAX_FACTS);
        a.shown = a.facts.len();
        a.more = Some(format!("{} more facts not shown: narrow the question (a device, a state, a VLAN or a longer prefix).", a.total - MAX_FACTS));
    }
    Ok(a)
}

/// `query` asked of `run`, with every fact: for a reader that takes a long
/// answer in parts.
pub fn ask_all(run: &Run<'_>, query: &Query) -> Result<Answer, String> {
    let ctx = Ctx::new(run);
    let (facts, coverage, notes) = match query {
        Query::Locate { what } => locate(&ctx, what),
        Query::PortsInVlan { vlan } => ports_in_vlan(&ctx, *vlan)?,
        Query::TrunkVlanNotOnFarSide { vlan } => trunk_vlan_not_on_far_side(&ctx, *vlan)?,
        Query::WhoRoutes { prefix, vrf } => who_routes(&ctx, prefix, vrf.as_deref())?,
        Query::Devices { filter } => devices(&ctx, filter.as_deref()),
        Query::NeighborsOf { name } => neighbors_of(&ctx, name)?,
        Query::Interfaces { on, state } => interfaces(&ctx, on.as_deref(), state.as_deref())?,
    };
    let total = facts.len();
    Ok(Answer {
        query: query.name().to_string(),
        run: run.id.to_string(),
        run_source: run.source.to_string(),
        run_started: when(run.started_ms),
        run_started_ms: run.started_ms,
        times: ctx.at_kind.times().to_string(),
        shown: facts.len(),
        facts,
        coverage,
        notes,
        total,
        more: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_takes_only_its_own_arguments() {
        assert_eq!(
            Query::parse("locate", &json!({ "what": " 0210.0101.0001 " })).unwrap(),
            Query::Locate {
                what: "0210.0101.0001".into()
            }
        );
        assert_eq!(
            Query::parse("ports_in_vlan", &json!({ "vlan": "30" })).unwrap(),
            Query::PortsInVlan { vlan: 30 }
        );
        assert_eq!(
            Query::parse("devices", &Value::Null).unwrap(),
            Query::Devices { filter: None }
        );
        assert!(Query::parse("locate", &json!({}))
            .unwrap_err()
            .starts_with("locate needs what"));
        assert!(
            Query::parse("locate", &json!({ "what": "x", "sql": "select" }))
                .unwrap_err()
                .contains("does not take sql")
        );
        assert!(Query::parse("ports_in_vlan", &json!({ "vlan": 5000 })).is_err());
        assert!(Query::parse("interfaces", &json!({ "state": "flapping" }))
            .unwrap_err()
            .contains("up, down, admin-down, err-disabled"));
        assert!(Query::parse("select * from d_arp", &Value::Null)
            .unwrap_err()
            .contains("There is no query called"));
        for q in QUERIES {
            assert!(
                q.args
                    .iter()
                    .all(|a| matches!(a.kind, "string" | "integer")),
                "{}",
                q.name
            );
        }
        assert_eq!(list().as_array().unwrap().len(), QUERIES.len());
    }

    #[test]
    fn a_prefix_holds_what_falls_inside_it() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        assert!(holds(ip("10.30.0.0"), 24, ip("10.30.0.5"), 32));
        assert!(holds(ip("0.0.0.0"), 0, ip("10.30.0.5"), 32));
        assert!(!holds(ip("10.30.0.0"), 24, ip("10.31.0.5"), 32));
        assert!(
            !holds(ip("10.30.0.0"), 24, ip("10.30.0.0"), 16),
            "a shorter prefix is not inside a longer one"
        );
        assert!(!holds(ip("10.30.0.0"), 24, ip("2001:db8::1"), 128));
        assert!(holds(ip("2001:db8::"), 32, ip("2001:db8::1"), 128));
    }

    #[test]
    fn a_vlan_table_and_a_vrf_read_by_any_spelling() {
        assert_eq!(vrf_key(None), "default");
        assert_eq!(vrf_key(Some("Global")), "default");
        assert_eq!(vrf_key(Some("Mgmt-vrf")), "Mgmt-vrf");
        assert_eq!(dotted("0210aa0101ff"), "0210.aa01.01ff");
    }
}
