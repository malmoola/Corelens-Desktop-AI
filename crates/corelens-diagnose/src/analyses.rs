//! What no single device can show: the two ends of a link compared, the
//! same VLAN's root and gateway across switches, an address claimed twice,
//! the diagram against what the devices say, and this run against the
//! last. They read the tables the playbooks fill (`interfaces`,
//! `switchport`, `neighbors`, `stp_root`, `fhrp`, `arp`, `ip_interfaces`,
//! `ospf`, `vlans`, `helpers`), so they do not care which vendor said it.
//! What each finding is called, how bad it is and which fix it takes is
//! data, in `resources/diagnose/analyses.yaml`. Each finding cites every
//! answer it was read from: the rows it compared, or the whole table where
//! what a device lacks counts, each traced to the command that filled it
//! and when that was answered.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::correlate::Port;
use crate::model::{Cite, Finding, NotChecked, Sources, TopoLink};
use crate::playbook::{Layer, Severity};
use crate::rules::{finding_id, say};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisSpec {
    pub id: String,
    pub title: String,
    pub layer: Layer,
    pub severity: Severity,
    pub says: String,
    #[serde(default)]
    pub key: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub fix: Option<String>,
    pub passed: String,
    /// The tables the comparison reads, so an investigation can ask only
    /// the commands that fill them.
    #[serde(default)]
    pub needs: Vec<String>,
    /// Other tables it reads its rows with: asked for with them, and no
    /// reason by themselves to look at a device.
    #[serde(default)]
    pub with: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Analyses {
    pub format: u32,
    pub version: u32,
    pub analyses: Vec<AnalysisSpec>,
}

impl Analyses {
    pub fn get(&self, id: &str) -> Option<&AnalysisSpec> {
        self.analyses.iter().find(|a| a.id == id)
    }
}

/// One device's tables, in the tables' own field names.
pub type DeviceTables = BTreeMap<String, Vec<BTreeMap<String, String>>>;

/// What the analyses are given.
pub struct Input<'a> {
    /// Device name → its tables, for the devices reached this run.
    pub now: &'a BTreeMap<String, DeviceTables>,
    /// The same, from the previous run of this scope, when there was one.
    pub before: Option<&'a BTreeMap<String, DeviceTables>>,
    pub links: &'a [TopoLink],
    /// Device name → its role in the project ("core", "access", …).
    pub roles: &'a BTreeMap<String, String>,
    /// Device name → the answers that filled its tables this run.
    pub sources: &'a BTreeMap<String, Sources>,
    /// The previous run's id and the answers that filled its tables, when
    /// there was one.
    pub before_sources: Option<(&'a str, &'a BTreeMap<String, Sources>)>,
}

/// One row of a table.
type TableRow = BTreeMap<String, String>;

/// What a comparison read on one device: a row, or the whole table where
/// what it lacks counts too.
#[derive(Clone, Copy)]
struct Read<'r> {
    device: &'r str,
    table: &'static str,
    /// A reference into the input's own table, so its answer can be found.
    row: Option<&'r TableRow>,
    /// Read from the previous run's tables.
    before: bool,
}

fn row_of<'r>(device: &'r str, table: &'static str, row: &'r TableRow) -> Read<'r> {
    Read {
        device,
        table,
        row: Some(row),
        before: false,
    }
}

fn whole<'r>(device: &'r str, table: &'static str) -> Read<'r> {
    Read {
        device,
        table,
        row: None,
        before: false,
    }
}

fn earlier<'r>(device: &'r str, table: &'static str, row: &'r TableRow) -> Read<'r> {
    Read {
        device,
        table,
        row: Some(row),
        before: true,
    }
}

/// The answers a read came from: the one that filled its row, or every one
/// that filled its table. Nothing where the table was never filled.
fn resolve(input: &Input<'_>, r: &Read<'_>) -> Vec<Cite> {
    let (tables, sources, run) = if r.before {
        match (input.before, input.before_sources) {
            (Some(t), Some((id, s))) => (t, s, id),
            _ => return Vec::new(),
        }
    } else {
        (input.now, input.sources, "")
    };
    let Some(filled) = sources.get(r.device).and_then(|s| s.get(r.table)) else {
        return Vec::new();
    };
    let index = r.row.and_then(|row| {
        tables
            .get(r.device)
            .and_then(|t| rows(t, r.table).iter().position(|x| std::ptr::eq(x, row)))
    });
    filled
        .iter()
        .filter(|s| index.is_none_or(|i| s.rows.contains(&i)))
        .map(|s| Cite {
            device: r.device.to_string(),
            table: r.table.to_string(),
            command: s.command.clone(),
            at_ms: s.asked_ms,
            run: run.to_string(),
            collected: false,
        })
        .collect()
}

/// Every read's answers, each once, those of `device` first.
fn cites(input: &Input<'_>, device: &str, reads: &[Read<'_>]) -> Vec<Cite> {
    let mut out: Vec<Cite> = Vec::new();
    for c in reads.iter().flat_map(|r| resolve(input, r)) {
        if !out.iter().any(|o| {
            o.device == c.device && o.command == c.command && o.at_ms == c.at_ms && o.run == c.run
        }) {
            out.push(c);
        }
    }
    out.sort_by_key(|c| c.device != device);
    out
}

/// A port's name in one spelling: `GigabitEthernet1/0/1`, `Gi1/0/1` and
/// `gi1/0/1` are the same port.
pub fn canon_port(p: &str) -> String {
    let p = p.trim().to_ascii_lowercase().replace(' ', "");
    let split = p.find(|c: char| c.is_ascii_digit()).unwrap_or(p.len());
    let (letters, rest) = p.split_at(split);
    let short = match letters {
        l if l.starts_with("gi") => "gi",
        l if l.starts_with("te") => "te",
        l if l.starts_with("fa") => "fa",
        l if l.starts_with("twe") => "twe",
        l if l.starts_with("two") || l == "tw" => "tw",
        l if l.starts_with("fo") => "fo",
        l if l.starts_with("hu") => "hu",
        l if l.starts_with("et") => "eth",
        l if l.starts_with("po") => "po",
        l if l.starts_with("vl") => "vlan",
        l if l.starts_with("mg") || l.starts_with("ma") => "mgmt",
        l => l,
    };
    format!("{short}{rest}")
}

/// Where a port comes among a device's others: by kind, then by number, so
/// `Gi1/0/2` is before `Gi1/0/10`.
pub(crate) fn port_order(p: &str) -> (String, Vec<u64>) {
    let p = canon_port(p);
    let split = p.find(|c: char| c.is_ascii_digit()).unwrap_or(p.len());
    let numbers = p[split..]
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .collect();
    (p[..split].to_string(), numbers)
}

/// A VLAN list as devices write one: `1-10,20`, `ALL`, `none`.
pub fn vlan_set(list: &str) -> BTreeSet<u16> {
    let l = list.trim().to_ascii_lowercase();
    if l.is_empty() || l == "none" {
        return BTreeSet::new();
    }
    if l == "all" || l == "1-4094" || l == "1-4095" {
        return (1..=4094).collect();
    }
    let mut out = BTreeSet::new();
    for part in l.split([',', ' ']).filter(|p| !p.is_empty()) {
        if let Some((a, b)) = part.split_once('-') {
            if let (Ok(a), Ok(b)) = (a.trim().parse::<u16>(), b.trim().parse::<u16>()) {
                if a <= b && b <= 4094 {
                    out.extend(a..=b);
                }
            }
        } else if let Ok(v) = part.parse::<u16>() {
            out.insert(v);
        }
    }
    out
}

pub(crate) fn rows<'a>(t: &'a DeviceTables, table: &str) -> &'a [BTreeMap<String, String>] {
    t.get(table).map(Vec::as_slice).unwrap_or(&[])
}

pub(crate) fn get<'a>(r: &'a BTreeMap<String, String>, f: &str) -> &'a str {
    r.get(f).map(String::as_str).unwrap_or("")
}

pub(crate) fn port_row<'a>(
    t: &'a DeviceTables,
    table: &str,
    field: &str,
    port: &str,
) -> Option<&'a BTreeMap<String, String>> {
    let want = canon_port(port);
    rows(t, table)
        .iter()
        .find(|r| canon_port(get(r, field)) == want)
}

/// The ports of a list as a table holds one, commas or spaces between
/// them; what is not a port's name (`--` for none) is left out.
fn port_list(list: &str) -> impl Iterator<Item = &str> {
    list.split([',', ' '])
        .map(str::trim)
        .filter(|p| p.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()))
}

/// The rows of `bundles` that say `port` is a member of a bundle (a
/// port-channel, a LAG), with the bundle's name as the device writes it.
pub(crate) fn bundle_of<'t>(t: &'t DeviceTables, port: &str) -> Option<&'t str> {
    let want = canon_port(port);
    rows(t, "bundles")
        .iter()
        .find(|r| {
            !get(r, "bundle").is_empty()
                && canon_port(get(r, "bundle")) != want
                && port_list(get(r, "members")).any(|m| canon_port(m) == want)
        })
        .map(|r| get(r, "bundle"))
}

/// A port a device names as a member of one of its bundles.
struct Member<'t> {
    /// Named as its own row names it.
    name: String,
    row: Option<&'t TableRow>,
    /// Its own row does not say what the bundle's does: a member the
    /// device has suspended, or one set by hand. It is a member all the
    /// same, and what is set on the bundle is applied to it.
    apart: bool,
}

/// One end of a link as the port a setting is made on.
struct End<'t> {
    /// The link's own port, or the bundle it is a member of.
    port: String,
    row: &'t TableRow,
    /// Where `port` is a bundle: every port its device names as a member
    /// of it, each named as its own row names it, with that row.
    members: Vec<Member<'t>>,
    /// The rows of `bundles` that name those members.
    named_by: Vec<&'t TableRow>,
    /// The far end's bundle, as `DEVICE PORT`, where the far device names
    /// one and this end's device names none for this end: this end, and
    /// `cabled`, are then the ports cabled to that bundle.
    cabled_into: Option<String>,
    /// The other ports of this device cabled to members of that bundle
    /// and set as this end is: this end stands for them too.
    cabled: Vec<(String, &'t TableRow)>,
    /// No link was given on that bundle itself, so nothing names this
    /// end's own bundle: `port` is one of the cabled ports, and nearly
    /// always a member of a bundle that was not read.
    unseen: bool,
}

impl End<'_> {
    /// The members by name: `Twe1/0/5, Twe1/0/6`.
    fn member_names(&self) -> String {
        self.members
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// What a finding on this end says of its members, as evidence: which
    /// they are, and which of them are not set as the bundle is.
    fn members_said(&self, device: &str, what: &str) -> Vec<String> {
        if self.members.is_empty() {
            return Vec::new();
        }
        let mut out = vec![format!(
            "Member ports of {device} {}, which take {what} from it: {}",
            self.port,
            self.member_names()
        )];
        let apart: Vec<&str> = self
            .members
            .iter()
            .filter(|m| m.apart)
            .map(|m| m.name.as_str())
            .collect();
        if !apart.is_empty() {
            out.push(format!(
                "Of those, set differently from {} where this run read them: {}",
                self.port,
                apart.join(", ")
            ));
        }
        out
    }

    /// What a finding says of an end whose device named no bundle for it
    /// while the far end is one: which of its ports are cabled to that
    /// bundle, and what that makes of them.
    fn cabled_said(&self, device: &str) -> Option<String> {
        let into = self.cabled_into.as_deref()?;
        let others: Vec<&str> = self.cabled.iter().map(|(p, _)| p.as_str()).collect();
        if self.unseen {
            let mut ports = vec![self.port.as_str()];
            ports.extend(others);
            return Some(format!(
                "{device} {} {} cabled to member ports of {into}, a port-channel, so most likely in a port-channel of {device} that this run did not read",
                ports.join(", "),
                if ports.len() == 1 { "is" } else { "are, set alike, and" }
            ));
        }
        (!others.is_empty()).then(|| {
            format!(
                "{device} {} {} cabled to member ports of {into} and set as {device} {} is",
                others.join(", "),
                if others.len() == 1 { "is" } else { "are" },
                self.port
            )
        })
    }

    /// The rows read for this end: its own, its members', the rows that
    /// say they are members, and those of the ports it stands for.
    fn reads<'r>(&'r self, device: &'r str, table: &'static str) -> Vec<Read<'r>> {
        let mut out = vec![row_of(device, table, self.row)];
        out.extend(
            self.members
                .iter()
                .filter_map(|m| m.row.map(|r| row_of(device, table, r))),
        );
        out.extend(self.named_by.iter().map(|r| row_of(device, "bundles", r)));
        out.extend(self.cabled.iter().map(|(_, r)| row_of(device, table, r)));
        out
    }
}

/// The end of a link as the port its settings in `table` are made on. A
/// member of a port-channel takes them from the bundle: two switches
/// joined by a bundle of four ports are joined by one trunk, not four, and
/// what is wrong with it is wrong once. So the end is the bundle when the
/// port is a member whose own row says the same as the bundle's (`same`),
/// or has none; a member set apart from its bundle is an end of its own.
/// A bundle's members are every port its device names as one, set as the
/// bundle is or not: what is configured on the bundle reaches them all.
/// Nothing when the table has no row for either.
fn end_of<'t>(
    t: &'t DeviceTables,
    port: &str,
    table: &str,
    same: &dyn Fn(&TableRow, &TableRow) -> bool,
) -> Option<End<'t>> {
    let own = port_row(t, table, "port", port);
    let bundle = bundle_of(t, port)
        .and_then(|b| port_row(t, table, "port", b).map(|row| (b, row)))
        .filter(|(_, row)| own.is_none_or(|o| same(o, row)));
    let (port, row) = match (bundle, own) {
        // Named as the table's own row names the bundle.
        (Some((b, row)), _) => (
            Some(get(row, "port"))
                .filter(|p| !p.is_empty())
                .unwrap_or(b)
                .to_string(),
            row,
        ),
        (None, Some(row)) => (port.to_string(), row),
        (None, None) => return None,
    };
    let want = canon_port(&port);
    let mut members: Vec<Member<'t>> = Vec::new();
    let mut named_by = Vec::new();
    for r in rows(t, "bundles")
        .iter()
        .filter(|r| canon_port(get(r, "bundle")) == want)
    {
        let mut any = false;
        for m in port_list(get(r, "members")) {
            if canon_port(m) == want {
                continue;
            }
            any = true;
            let theirs = port_row(t, table, "port", m);
            let name = theirs.map(|o| get(o, "port")).unwrap_or(m);
            if !members
                .iter()
                .any(|n| canon_port(&n.name) == canon_port(name))
            {
                members.push(Member {
                    name: name.to_string(),
                    row: theirs,
                    apart: theirs.is_some_and(|o| !same(o, row)),
                });
            }
        }
        if any {
            named_by.push(r);
        }
    }
    Some(End {
        port,
        row,
        members,
        named_by,
        cabled_into: None,
        cabled: Vec::new(),
        unseen: false,
    })
}

/// The two ends a setting is compared on across one link.
struct Pair<'t> {
    ea: End<'t>,
    eb: End<'t>,
}

/// Each link as the ends a setting in `table` is compared on, once for
/// each pair of ends: `Some` at the link the comparison is made at, `None`
/// at a link that is another cable of a bundle already compared.
///
/// Two ends that both name their bundle are that pair of bundles, however
/// many of its cables are links here. Where only one device says which
/// ports its bundle is made of (the other's platform has no command for
/// it at this depth, or none at all), the other end's cables are still
/// one trunk: its ports cabled to members of that bundle, and set alike,
/// are compared once. On the port the link drawn on the bundle itself
/// names, where there is one; else on the first cabled port, which then
/// says that its own bundle was not read.
fn pairs<'t>(
    now: &'t BTreeMap<String, DeviceTables>,
    links: &[TopoLink],
    table: &str,
    same: &dyn Fn(&TableRow, &TableRow) -> bool,
) -> Vec<Option<Pair<'t>>> {
    /// A bundle one device names, and the device at its far end that names
    /// none for its own end.
    type Group = (String, String, String);
    struct Entry<'t> {
        pair: Pair<'t>,
        /// The group, whether the silent end is `eb`, and whether the link
        /// was given on the bundle itself.
        group: Option<(Group, bool, bool)>,
    }
    // A device that names no bundle at all was not asked, or has no way
    // to say: one that names some and not this port has said the port is
    // in none, and is compared as it stands.
    let silent = |t: &DeviceTables| rows(t, "bundles").is_empty();
    let mut entries: Vec<Option<Entry<'t>>> = Vec::with_capacity(links.len());
    for l in links {
        let (Some(ta), Some(tb)) = (now.get(&l.a), now.get(&l.b)) else {
            entries.push(None);
            continue;
        };
        let (Some(mut ea), Some(mut eb)) = (
            end_of(ta, &l.a_port, table, same),
            end_of(tb, &l.b_port, table, same),
        ) else {
            entries.push(None);
            continue;
        };
        let group = if !ea.members.is_empty() && silent(tb) {
            eb.cabled_into = Some(format!("{} {}", l.a, ea.port));
            Some((
                (l.a.to_lowercase(), canon_port(&ea.port), l.b.to_lowercase()),
                true,
                canon_port(&l.a_port) == canon_port(&ea.port),
            ))
        } else if !eb.members.is_empty() && silent(ta) {
            ea.cabled_into = Some(format!("{} {}", l.b, eb.port));
            Some((
                (l.b.to_lowercase(), canon_port(&eb.port), l.a.to_lowercase()),
                false,
                canon_port(&l.b_port) == canon_port(&eb.port),
            ))
        } else {
            None
        };
        entries.push(Some(Entry {
            pair: Pair { ea, eb },
            group,
        }));
    }
    // The link each group is compared at: the first given on the bundle
    // itself, else its first cable.
    let mut at: BTreeMap<Group, (usize, bool)> = BTreeMap::new();
    for (i, e) in entries.iter().enumerate() {
        if let Some((g, _, direct)) = e.as_ref().and_then(|e| e.group.as_ref()) {
            match at.get(g) {
                Some((_, true)) => {}
                Some((_, false)) if !direct => {}
                _ => {
                    at.insert(g.clone(), (i, *direct));
                }
            }
        }
    }
    // Each other cable of a group is folded into that comparison when its
    // port is set as the one compared; one set differently is compared on
    // its own, and is cabled into the bundle all the same.
    for i in 0..entries.len() {
        let Some((g, silent_b, direct)) = entries[i].as_ref().and_then(|e| e.group.clone()) else {
            continue;
        };
        let (rep, rep_direct) = at[&g];
        if i == rep {
            let e = entries[i].as_mut().expect("the entry just read");
            let end = if silent_b {
                &mut e.pair.eb
            } else {
                &mut e.pair.ea
            };
            end.unseen = !rep_direct;
            continue;
        }
        if direct {
            // A second link given on the bundle: compared as it is given.
            continue;
        }
        let (port, row) = {
            let e = entries[i].as_ref().expect("the entry just read");
            let end = if silent_b { &e.pair.eb } else { &e.pair.ea };
            (end.port.clone(), end.row)
        };
        let folded = {
            let r = entries[rep].as_mut().expect("a group's own link");
            let rep_silent_b = r.group.as_ref().is_some_and(|(_, b, _)| *b);
            let end = if rep_silent_b {
                &mut r.pair.eb
            } else {
                &mut r.pair.ea
            };
            let fits = std::ptr::eq(end.row, row) || same(row, end.row);
            if fits
                && canon_port(&end.port) != canon_port(&port)
                && !end
                    .cabled
                    .iter()
                    .any(|(p, _)| canon_port(p) == canon_port(&port))
            {
                end.cabled.push((port, row));
            }
            fits
        };
        if folded {
            entries[i] = None;
        } else {
            let e = entries[i].as_mut().expect("the entry just read");
            let end = if silent_b {
                &mut e.pair.eb
            } else {
                &mut e.pair.ea
            };
            end.unseen = true;
        }
    }
    let mut seen = BTreeSet::new();
    links
        .iter()
        .zip(entries)
        .map(|(l, e)| {
            let pair = e?.pair;
            seen.insert(link_key(&l.a, &pair.ea.port, &l.b, &pair.eb.port))
                .then_some(pair)
        })
        .collect()
}

/// A link by its two ends, whichever way round it was given.
fn link_key(a: &str, a_port: &str, b: &str, b_port: &str) -> [(String, String); 2] {
    let mut k = [
        (a.to_lowercase(), canon_port(a_port)),
        (b.to_lowercase(), canon_port(b_port)),
    ];
    k.sort();
    k
}

/// The two ends of every link both of whose devices were reached: the
/// diagram's links, and those the devices' own neighbour tables show.
fn ends(input: &Input<'_>) -> Vec<TopoLink> {
    let mut out: Vec<TopoLink> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut add = |l: TopoLink, out: &mut Vec<TopoLink>| {
        if l.a_port.is_empty() || l.b_port.is_empty() {
            return;
        }
        if seen.insert(link_key(&l.a, &l.a_port, &l.b, &l.b_port)) {
            out.push(l);
        }
    };
    for l in input.links {
        if input.now.contains_key(&l.a) && input.now.contains_key(&l.b) {
            add(l.clone(), &mut out);
        }
    }
    for (dev, t) in input.now {
        for n in rows(t, "neighbors") {
            let remote = get(n, "remote");
            if let Some(peer) = peer_named(input, remote) {
                if &peer != dev {
                    add(
                        TopoLink {
                            a: dev.clone(),
                            a_port: get(n, "local_port").into(),
                            b: peer,
                            b_port: get(n, "remote_port").into(),
                        },
                        &mut out,
                    );
                }
            }
        }
    }
    out
}

/// A port as an end of a cable: Junos's unit 0 is its port.
pub(crate) fn cable_end(device: &str, port: &str) -> Port {
    let p = canon_port(port);
    (
        device.to_lowercase(),
        p.strip_suffix(".0").unwrap_or(&p).to_string(),
    )
}

/// The two ports of every link between two reached devices, and, where a
/// cable is a member of a port-channel at each end, the two port-channels.
/// A name the device has no such port for (an LLDP neighbour's words for
/// its port, a label typed on the diagram) is no end of a cable.
pub(crate) fn port_pairs(input: &Input<'_>) -> Vec<(Port, Port)> {
    let has = |t: &DeviceTables, device: &str, port: &str| {
        let ports = rows(t, "interfaces");
        let want = cable_end(device, port);
        ports.is_empty()
            || ports
                .iter()
                .any(|r| cable_end(device, get(r, "port")) == want)
    };
    let mut out = Vec::new();
    for l in ends(input) {
        let (Some(ta), Some(tb)) = (input.now.get(&l.a), input.now.get(&l.b)) else {
            continue;
        };
        if !has(ta, &l.a, &l.a_port) || !has(tb, &l.b, &l.b_port) {
            continue;
        }
        out.push((cable_end(&l.a, &l.a_port), cable_end(&l.b, &l.b_port)));
        if let (Some(a), Some(b)) = (bundle_of(ta, &l.a_port), bundle_of(tb, &l.b_port)) {
            out.push((cable_end(&l.a, a), cable_end(&l.b, b)));
        }
    }
    out
}

/// The field of a `neighbors` row with the port's description, beside
/// `remote_port`, its port id, where the neighbour said both (LLDP).
const PORT_DESCRIPTION: &str = "remote_port_description";

/// Settles what each neighbour's port is called, where it said two things
/// of it. The port id is the port, but not for every maker: Junos sends an
/// interface index and others a MAC address, and name the port in the
/// description, which on most platforms is a person's own words. What the
/// neighbour itself lists as a port, where it was read, is its port; else
/// the id, unless it is a number or a MAC address and the description
/// reads as a port's name.
pub(crate) fn settle_neighbour_ports(tables: &mut BTreeMap<String, DeviceTables>) {
    let mut names: BTreeMap<(String, usize), String> = BTreeMap::new();
    for (device, t) in tables.iter() {
        for (i, n) in rows(t, "neighbors").iter().enumerate() {
            let (id, said) = (get(n, "remote_port"), get(n, PORT_DESCRIPTION));
            if said.trim().is_empty() {
                continue;
            }
            let peer = named_among(tables, get(n, "remote"));
            let lists = |port: &str| {
                peer.as_ref().is_some_and(|p| {
                    let want = cable_end(p, port);
                    rows(&tables[p], "interfaces")
                        .iter()
                        .any(|r| cable_end(p, get(r, "port")) == want)
                })
            };
            if !lists(id) && (lists(said) || (!names_a_port(id) && reads_as_a_port(said))) {
                names.insert((device.clone(), i), said.trim().to_string());
            }
        }
    }
    for (device, t) in tables.iter_mut() {
        for (i, n) in t.get_mut("neighbors").into_iter().flatten().enumerate() {
            n.remove(PORT_DESCRIPTION);
            if let Some(name) = names.remove(&(device.clone(), i)) {
                n.insert("remote_port".into(), name);
            }
        }
    }
}

/// Whether a port id is a name: not an interface index, not a MAC address.
fn names_a_port(id: &str) -> bool {
    let bare: String = id
        .trim()
        .chars()
        .filter(|c| !matches!(c, ':' | '.' | '-'))
        .collect();
    !(bare.is_empty()
        || id.trim().chars().all(|c| c.is_ascii_digit())
        || (bare.len() == 12 && bare.chars().all(|c| c.is_ascii_hexdigit())))
}

/// Whether a description reads as a port's name (`ge-0/0/0.0`, `eth0`,
/// `D10`, `13`, `Port 5`) rather than as a person's words.
fn reads_as_a_port(said: &str) -> bool {
    static NAME: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        regex::Regex::new(r"^(?:[A-Za-z][A-Za-z\-]{0,30} ?)?\d{1,4}(?:[/.:]\d{1,4})*$")
            .expect("fixed")
    })
    .is_match(said.trim())
}

/// The reached device a neighbour table's name means: `SW2`,
/// `SW2.example.test`, `SW2(FDO123)`.
fn peer_named(input: &Input<'_>, remote: &str) -> Option<String> {
    named_among(input.now, remote)
}

pub(crate) fn named_among(now: &BTreeMap<String, DeviceTables>, remote: &str) -> Option<String> {
    let r = remote.trim().to_ascii_lowercase();
    let base = r.split(['.', '(']).next().unwrap_or("");
    now.keys()
        .find(|d| {
            let d = d.to_ascii_lowercase();
            !d.is_empty() && (d == r || d == base)
        })
        .cloned()
}

struct Out<'a> {
    specs: &'a Analyses,
    input: &'a Input<'a>,
    findings: Vec<Finding>,
    /// Analyses that ran (had something to compare) and found nothing.
    ran: BTreeSet<String>,
    /// What an analysis could not settle, device by device: it did not run
    /// for that.
    gaps: Vec<NotChecked>,
    /// The finding of an open ring → the ring's ports.
    open_rings: BTreeMap<String, BTreeSet<Port>>,
}

impl Out<'_> {
    fn ran(&mut self, id: &str) {
        self.ran.insert(id.to_string());
    }
    /// A finding of `id` on `device`, citing what `reads` were answered by;
    /// the finding's own id.
    fn add(
        &mut self,
        id: &str,
        device: &str,
        fields: BTreeMap<String, String>,
        evidence: Vec<String>,
        reads: &[Read<'_>],
    ) -> Option<String> {
        self.ran(id);
        let mut f = make(self.specs, id, device, fields, evidence)?;
        f.cited(cites(self.input, device, reads));
        let id = f.id.clone();
        if !self.findings.iter().any(|x| x.id == f.id) {
            self.findings.push(f);
        }
        Some(id)
    }
}

/// A finding of analysis `id`, worded as its spec says.
pub fn make(
    specs: &Analyses,
    id: &str,
    device: &str,
    fields: BTreeMap<String, String>,
    evidence: Vec<String>,
) -> Option<Finding> {
    let spec = specs.get(id)?;
    let mut ev: Vec<String> = spec
        .evidence
        .iter()
        .filter_map(|f| {
            fields
                .get(f)
                .filter(|v| !v.is_empty())
                .map(|v| format!("{f}: {v}"))
        })
        .collect();
    ev.extend(evidence);
    Some(Finding {
        id: finding_id(id, device, &spec.key, &fields),
        check: id.to_string(),
        title: spec.title.clone(),
        layer: spec.layer,
        severity: spec.severity,
        device: device.to_string(),
        says: say(&spec.says, device, &fields),
        fields,
        evidence: ev,
        fix: spec.fix.clone(),
        command: String::new(),
        asked_ms: 0,
        cites: Vec::new(),
    })
}

/// The lines of a configuration that are configuration: blank lines,
/// comments, the banner the device prints around it, and what `ignore`
/// matches are not.
/// IOS's line above a saved configuration, "Using 5738 out of 2097152
/// bytes" (with ", uncompressed size = … bytes" when compressed): how much
/// of NVRAM it fills, not configuration.
fn is_nvram_size(t: &str) -> bool {
    t.starts_with("Using ") && t.contains(" out of ") && t.contains(" bytes")
}

fn config_lines(text: &str, ignore: &[regex::Regex]) -> Vec<String> {
    text.replace("\r\n", "\n")
        .lines()
        .map(str::trim_end)
        .filter(|l| {
            let t = l.trim();
            !t.is_empty()
                && t != "!"
                && !t.starts_with("Building configuration")
                && !t.starts_with("Current configuration")
                && !is_nvram_size(t)
                && !t.starts_with("!Time:")
                && !t.starts_with("!Command:")
                && t != "end"
                && !ignore.iter().any(|r| r.is_match(l))
        })
        .map(str::to_string)
        .collect()
}

/// What one configuration has that the other lacks: `('-', line)` for a
/// line only `from` has, `('+', line)` for one only `to` has. The lines are
/// returned bare, so whoever shows them can redact each as the
/// configuration line it is before marking it.
pub fn config_diff(from: &str, to: &str, ignore: &[regex::Regex]) -> Vec<(char, String)> {
    let a = config_lines(from, ignore);
    let b = config_lines(to, ignore);
    let sa: BTreeSet<&String> = a.iter().collect();
    let sb: BTreeSet<&String> = b.iter().collect();
    let mut out: Vec<(char, String)> = a
        .iter()
        .filter(|l| !sb.contains(l))
        .map(|l| ('-', l.clone()))
        .collect();
    out.extend(
        b.iter()
            .filter(|l| !sa.contains(l))
            .map(|l| ('+', l.clone())),
    );
    out
}

fn f(pairs: &[(&str, String)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

pub(crate) fn is_trunk(r: &BTreeMap<String, String>) -> bool {
    get(r, "mode").to_ascii_lowercase().contains("trunk")
}

pub(crate) fn vlans_on(t: &DeviceTables) -> BTreeSet<u16> {
    rows(t, "vlans")
        .iter()
        .filter(|r| !get(r, "status").to_ascii_lowercase().contains("suspend"))
        .filter_map(|r| get(r, "vlan").parse().ok())
        .collect()
}

/// Duplex as one word: `a-full` and `full` are both `full`.
fn duplex(s: &str) -> String {
    s.to_ascii_lowercase().trim_start_matches("a-").to_string()
}

fn hard_set(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    !l.starts_with("a-") && !l.starts_with("auto") && !l.is_empty()
}

fn up(status: &str) -> bool {
    matches!(status.to_ascii_lowercase().as_str(), "up" | "connected")
}

/// What the analyses came to.
#[derive(Debug, Default)]
pub struct Judged {
    pub findings: Vec<Finding>,
    /// Those that ran and found nothing.
    pub passed: BTreeSet<String>,
    /// What kept one from saying so, on which device.
    pub gaps: Vec<NotChecked>,
    /// The id of a finding of an open ring → the ring's ports.
    pub(crate) open_rings: BTreeMap<String, BTreeSet<Port>>,
}

/// Every analysis' findings, and those that ran and found nothing.
pub fn run<'a>(specs: &'a Analyses, input: &'a Input<'a>) -> (Vec<Finding>, BTreeSet<String>) {
    let judged = judge(specs, input);
    (judged.findings, judged.passed)
}

/// Every analysis, in a fixed order.
pub fn judge<'a>(specs: &'a Analyses, input: &'a Input<'a>) -> Judged {
    let mut out = Out {
        specs,
        input,
        findings: Vec::new(),
        ran: BTreeSet::new(),
        gaps: Vec::new(),
        open_rings: BTreeMap::new(),
    };
    let links = ends(input);
    link_checks(&mut out, input, &links);
    expected_up(&mut out, input, &links);
    spanning_tree(&mut out, input);
    bridging_loops(&mut out, input);
    gateways(&mut out, input);
    addresses(&mut out, input);
    drift(&mut out, input);
    ospf(&mut out, input);
    helpers(&mut out, input);
    route_targets(&mut out, input);
    nat_rules(&mut out, input);
    acl_order(&mut out, input);
    vpn_peers(&mut out, input);
    addressed_ports(&mut out, input);
    access_points(&mut out, input);
    let passed = out
        .ran
        .iter()
        .filter(|id| !out.findings.iter().any(|f| &&f.check == id))
        .cloned()
        .collect();
    Judged {
        findings: out.findings,
        passed,
        gaps: out.gaps,
        open_rings: out.open_rings,
    }
}

/// What a finding on `end` holds of the bundle it is, or is cabled into:
/// its members where its device names them, and the far bundle where its
/// own was not read, which is what leaves its fix to the engineer.
fn bundle_fields(end: &End<'_>, fields: &mut Vec<(&'static str, String)>) {
    if !end.members.is_empty() {
        fields.push((crate::plan::BUNDLE_MEMBERS, end.member_names()));
    }
    if end.unseen {
        if let Some(into) = &end.cabled_into {
            fields.push((crate::plan::BUNDLE_UNSEEN, into.clone()));
        }
    }
}

/// Whether two switchport rows say the same of a trunk: both trunks or
/// neither, the same VLANs allowed, the same native VLAN.
fn same_trunk(a: &TableRow, b: &TableRow) -> bool {
    is_trunk(a) == is_trunk(b)
        && vlan_set(get(a, "allowed")) == vlan_set(get(b, "allowed"))
        && get(a, "native") == get(b, "native")
}

fn same_mtu(a: &TableRow, b: &TableRow) -> bool {
    get(a, "mtu") == get(b, "mtu")
}

fn link_checks(out: &mut Out<'_>, input: &Input<'_>, links: &[TopoLink]) {
    // What a trunk carries and how long a frame it takes are set on a
    // port-channel and followed by its members, so each is compared once
    // for the bundle, however many of its cables are links here.
    let mut trunks = pairs(input.now, links, "switchport", &same_trunk);
    let mut mtus = pairs(input.now, links, "counters", &same_mtu);
    for (i, l) in links.iter().enumerate() {
        let (ta, tb) = (&input.now[&l.a], &input.now[&l.b]);
        if let Some(Pair { ea, eb }) = trunks[i].take() {
            let (sa, sb) = (ea.row, eb.row);
            if is_trunk(sa) && is_trunk(sb) {
                out.ran("x.trunk_vlan_mismatch");
                out.ran("x.native_vlan_mismatch");
                let (aa, ab) = (vlan_set(get(sa, "allowed")), vlan_set(get(sb, "allowed")));
                let both: BTreeSet<u16> =
                    vlans_on(ta).intersection(&vlans_on(tb)).copied().collect();
                let mut reads = ea.reads(&l.a, "switchport");
                reads.extend(eb.reads(&l.b, "switchport"));
                let with_vlans: Vec<Read<'_>> = reads
                    .iter()
                    .copied()
                    .chain([whole(&l.a, "vlans"), whole(&l.b, "vlans")])
                    .collect();
                for (dev, end, peer, far, have, lack) in [
                    (&l.a, &ea, &l.b, &eb, &ab, &aa),
                    (&l.b, &eb, &l.a, &ea, &aa, &ab),
                ] {
                    for v in have.difference(lack).filter(|v| both.contains(v)) {
                        let (port, peer_port) = (&end.port, &far.port);
                        let allowed = get(end.row, "allowed");
                        let mut fields = vec![
                            ("port", port.clone()),
                            ("vlan", v.to_string()),
                            ("peer", peer.clone()),
                            ("peer_port", peer_port.clone()),
                            ("allowed", allowed.to_string()),
                        ];
                        bundle_fields(end, &mut fields);
                        let mut evidence = vec![
                            format!("{dev} {port} allows: {allowed}"),
                            format!("{peer} {peer_port} allows: {}", get(far.row, "allowed")),
                        ];
                        evidence.extend(end.members_said(dev, "the VLANs it carries"));
                        evidence.extend(end.cabled_said(dev));
                        evidence.extend(far.cabled_said(peer));
                        out.add(
                            "x.trunk_vlan_mismatch",
                            dev,
                            f(&fields),
                            evidence,
                            &with_vlans,
                        );
                    }
                }
                let (na, nb) = (get(sa, "native"), get(sb, "native"));
                if !na.is_empty() && !nb.is_empty() && na != nb {
                    let mut fields = vec![
                        ("port", ea.port.clone()),
                        ("native", na.into()),
                        ("peer", l.b.clone()),
                        ("peer_port", eb.port.clone()),
                        ("peer_native", nb.into()),
                    ];
                    bundle_fields(&ea, &mut fields);
                    let evidence = ea
                        .members_said(&l.a, "its native VLAN")
                        .into_iter()
                        .chain(eb.members_said(&l.b, "its native VLAN"))
                        .chain(ea.cabled_said(&l.a))
                        .chain(eb.cabled_said(&l.b))
                        .collect();
                    out.add("x.native_vlan_mismatch", &l.a, f(&fields), evidence, &reads);
                }
            }
        }
        if let Some(Pair { ea, eb }) = mtus[i].take() {
            let (ma, mb) = (get(ea.row, "mtu"), get(eb.row, "mtu"));
            if !ma.is_empty() && !mb.is_empty() {
                out.ran("x.mtu_mismatch");
                if ma != mb {
                    // Said on the end that left the default, which is the one changed.
                    let a_changed = ma != "1500" || mb == "1500";
                    let (dev, end, peer, far, mine, theirs) = if a_changed {
                        (&l.a, &ea, &l.b, &eb, ma, mb)
                    } else {
                        (&l.b, &eb, &l.a, &ea, mb, ma)
                    };
                    let (port, peer_port) = (&end.port, &far.port);
                    let mut fields = vec![
                        ("port", port.clone()),
                        ("mtu", mine.into()),
                        ("peer", peer.clone()),
                        ("peer_port", peer_port.clone()),
                        ("peer_mtu", theirs.into()),
                    ];
                    bundle_fields(end, &mut fields);
                    let mut evidence = vec![
                        format!("{dev} {port}: MTU {mine} bytes"),
                        format!("{peer} {peer_port}: MTU {theirs} bytes"),
                    ];
                    evidence.extend(end.members_said(dev, "its MTU"));
                    evidence.extend(far.members_said(peer, "its MTU"));
                    evidence.extend(end.cabled_said(dev));
                    evidence.extend(far.cabled_said(peer));
                    let mut reads = ea.reads(&l.a, "counters");
                    reads.extend(eb.reads(&l.b, "counters"));
                    out.add("x.mtu_mismatch", dev, f(&fields), evidence, &reads);
                }
            }
        }
        if let (Some(ca), Some(cb)) = (
            port_row(ta, "counters", "port", &l.a_port),
            port_row(tb, "counters", "port", &l.b_port),
        ) {
            let crc = |r: &BTreeMap<String, String>| get(r, "crc").parse::<u64>().ok();
            if let (Some(xa), Some(xb)) = (crc(ca), crc(cb)) {
                out.ran("x.link_errors_both_ends");
                if xa > 0 && xb > 0 {
                    // Said on the end that counts more, where the damage shows most.
                    let (dev, port, peer, peer_port, mine, theirs) = if xa >= xb {
                        (&l.a, &l.a_port, &l.b, &l.b_port, xa, xb)
                    } else {
                        (&l.b, &l.b_port, &l.a, &l.a_port, xb, xa)
                    };
                    out.add(
                        "x.link_errors_both_ends",
                        dev,
                        f(&[
                            ("port", port.clone()),
                            ("crc", mine.to_string()),
                            ("peer", peer.clone()),
                            ("peer_port", peer_port.clone()),
                            ("peer_crc", theirs.to_string()),
                        ]),
                        vec![
                            format!("{dev} {port}: {mine} CRC errors"),
                            format!("{peer} {peer_port}: {theirs} CRC errors"),
                        ],
                        &[row_of(&l.a, "counters", ca), row_of(&l.b, "counters", cb)],
                    );
                }
            }
        }
        if let (Some(ia), Some(ib)) = (
            port_row(ta, "interfaces", "port", &l.a_port),
            port_row(tb, "interfaces", "port", &l.b_port),
        ) {
            if up(get(ia, "status")) && up(get(ib, "status")) {
                out.ran("x.duplex_mismatch");
                let (da, db) = (duplex(get(ia, "duplex")), duplex(get(ib, "duplex")));
                let (pa, pb) = (
                    get(ia, "speed")
                        .to_ascii_lowercase()
                        .trim_start_matches("a-")
                        .to_string(),
                    get(ib, "speed")
                        .to_ascii_lowercase()
                        .trim_start_matches("a-")
                        .to_string(),
                );
                let duplex_differs = !da.is_empty() && !db.is_empty() && da != db;
                let speed_differs = !pa.is_empty()
                    && !pb.is_empty()
                    && pa != pb
                    && !pa.starts_with("auto")
                    && !pb.starts_with("auto");
                if duplex_differs || speed_differs {
                    // The fix goes on the end that was set by hand (or the
                    // half-duplex one when both were).
                    let a_first = hard_set(get(ia, "duplex"))
                        && (!hard_set(get(ib, "duplex")) || da == "half");
                    let (dev, port, peer, peer_port, mine, theirs) = if a_first {
                        (&l.a, &l.a_port, &l.b, &l.b_port, ia, ib)
                    } else {
                        (&l.b, &l.b_port, &l.a, &l.a_port, ib, ia)
                    };
                    out.add(
                        "x.duplex_mismatch",
                        dev,
                        f(&[
                            ("port", port.clone()),
                            ("duplex", get(mine, "duplex").into()),
                            ("speed", get(mine, "speed").into()),
                            ("peer", peer.clone()),
                            ("peer_port", peer_port.clone()),
                            ("peer_duplex", get(theirs, "duplex").into()),
                            ("peer_speed", get(theirs, "speed").into()),
                        ]),
                        Vec::new(),
                        &[
                            row_of(&l.a, "interfaces", ia),
                            row_of(&l.b, "interfaces", ib),
                        ],
                    );
                }
            }
        }
    }
}

fn expected_up(out: &mut Out<'_>, input: &Input<'_>, links: &[TopoLink]) {
    // (device, port) → why it should be up, and what says so: the far end
    // of its link, or the port's own row in the previous run.
    let mut expected: BTreeMap<(String, String), (String, Vec<Read<'_>>)> = BTreeMap::new();
    for l in input.links.iter().chain(links) {
        for (d, p, peer, peer_port) in [
            (&l.a, &l.a_port, &l.b, &l.b_port),
            (&l.b, &l.b_port, &l.a, &l.a_port),
        ] {
            if !p.is_empty() {
                expected
                    .entry((d.clone(), canon_port(p)))
                    .or_insert_with(|| {
                        (
                            format!("it carries the link to {peer}"),
                            far_end(input, peer, peer_port, d),
                        )
                    });
            }
        }
    }
    if let Some(before) = input.before {
        for (d, t) in before {
            for r in rows(t, "interfaces") {
                if up(get(r, "status")) {
                    expected
                        .entry((d.clone(), canon_port(get(r, "port"))))
                        .or_insert_with(|| {
                            (
                                "it was up in the previous run".into(),
                                vec![earlier(d, "interfaces", r)],
                            )
                        });
                }
            }
        }
    }
    for ((dev, port), (why, because)) in &expected {
        let Some(t) = input.now.get(dev) else {
            continue;
        };
        let Some(r) = rows(t, "interfaces")
            .iter()
            .find(|r| &canon_port(get(r, "port")) == port)
        else {
            continue;
        };
        let status = get(r, "status").to_ascii_lowercase();
        out.ran("x.port_shut");
        out.ran("x.expected_up_down");
        let fields = f(&[
            ("port", get(r, "port").into()),
            ("status", status.clone()),
            ("why", why.clone()),
            ("description", get(r, "description").into()),
        ]);
        let mut reads = vec![row_of(dev, "interfaces", r)];
        reads.extend(because.iter().copied());
        match status.as_str() {
            "admin-down" | "disabled" => {
                out.add("x.port_shut", dev, fields, Vec::new(), &reads);
            }
            "down" | "notconnect" => {
                out.add("x.expected_up_down", dev, fields, Vec::new(), &reads);
            }
            _ => {}
        }
    }
}

/// The far end of a link, as its own device reported it: its port's row,
/// or else its neighbour rows that name `dev`.
fn far_end<'a>(input: &Input<'a>, peer: &str, peer_port: &str, dev: &str) -> Vec<Read<'a>> {
    let Some((name, t)) = input.now.get_key_value(peer) else {
        return Vec::new();
    };
    match port_row(t, "interfaces", "port", peer_port) {
        Some(r) if !peer_port.trim().is_empty() => vec![row_of(name, "interfaces", r)],
        _ => sees_back(input, peer, dev),
    }
}

/// `peer`'s neighbour rows that name `dev`.
fn sees_back<'a>(input: &Input<'a>, peer: &str, dev: &str) -> Vec<Read<'a>> {
    let Some((name, t)) = input.now.get_key_value(peer) else {
        return Vec::new();
    };
    rows(t, "neighbors")
        .iter()
        .filter(|n| peer_named(input, get(n, "remote")).as_deref() == Some(dev))
        .map(|n| row_of(name, "neighbors", n))
        .collect()
}

fn root_of<'t>(t: &'t DeviceTables, vlan: &str) -> Option<&'t TableRow> {
    rows(t, "stp_root").iter().find(|r| {
        get(r, "vlan")
            .trim_start_matches("VLAN")
            .trim_start_matches('0')
            == vlan.trim_start_matches('0')
    })
}

pub(crate) fn vlan_key(v: &str) -> String {
    v.to_ascii_uppercase()
        .trim_start_matches("VLAN")
        .trim_start_matches('0')
        .to_string()
}

/// No root port (IOS), or "This bridge is root" (NX-OS).
fn this_is_root(r: &BTreeMap<String, String>) -> bool {
    let p = get(r, "root_port").trim().to_ascii_lowercase();
    p.is_empty() || p.contains("this bridge") || p == "root"
}

fn spanning_tree(out: &mut Out<'_>, input: &Input<'_>) {
    // VLAN → (root bridge → the devices that say so, each with its row).
    type Saying<'t> = (&'t String, &'t TableRow);
    let mut roots: BTreeMap<String, BTreeMap<String, Vec<Saying<'_>>>> = BTreeMap::new();
    let mut is_root: BTreeMap<String, Saying<'_>> = BTreeMap::new();
    let mut priority: BTreeMap<String, String> = BTreeMap::new();
    for (dev, t) in input.now {
        for r in rows(t, "stp_root") {
            let v = vlan_key(get(r, "vlan"));
            roots
                .entry(v.clone())
                .or_default()
                .entry(get(r, "root_id").to_ascii_lowercase())
                .or_default()
                .push((dev, r));
            if this_is_root(r) {
                is_root.insert(v.clone(), (dev, r));
            }
            priority
                .entry(v)
                .or_insert_with(|| get(r, "priority").to_string());
        }
    }
    for (vlan, by_root) in &roots {
        out.ran("x.stp_root_disagree");
        let says = |d: &String| by_root.values().flatten().any(|(x, _)| *x == d);
        if by_root.len() > 1 && input.links.iter().any(|l| says(&l.a) && says(&l.b)) {
            let first = by_root
                .values()
                .next()
                .and_then(|d| d.first())
                .map(|(d, _)| (*d).clone())
                .unwrap_or_default();
            let said: Vec<String> = by_root
                .iter()
                .map(|(root, devs)| {
                    format!(
                        "{} see root {root}",
                        devs.iter()
                            .map(|(d, _)| d.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                })
                .collect();
            let reads: Vec<Read<'_>> = by_root
                .values()
                .flatten()
                .map(|(d, r)| row_of(d, "stp_root", r))
                .collect();
            out.add(
                "x.stp_root_disagree",
                &first,
                f(&[("vlan", vlan.clone()), ("roots", said.join("; "))]),
                said,
                &reads,
            );
        }
        if let Some((root_dev, root_row)) = is_root.get(vlan) {
            out.ran("x.stp_root_on_access");
            let role = input
                .roles
                .get(*root_dev)
                .map(|r| r.to_ascii_lowercase())
                .unwrap_or_default();
            // Only where a switch above access carries the VLAN and could be
            // its root: a branch's one switch, or a fabric leaf whose VLAN
            // stays on the leaf, is the root by design.
            let above: Vec<&Saying<'_>> = by_root
                .values()
                .flatten()
                .filter(|(d, _)| {
                    input
                        .roles
                        .get(*d)
                        .map(|r| r.to_ascii_lowercase())
                        .is_some_and(|r| r.contains("core") || r.contains("distribution"))
                })
                .collect();
            if !above.is_empty() && (role.contains("access") || role.contains("edge")) {
                let mut reads = vec![row_of(root_dev, "stp_root", root_row)];
                reads.extend(above.iter().map(|(d, r)| row_of(d, "stp_root", r)));
                out.add(
                    "x.stp_root_on_access",
                    root_dev,
                    f(&[("vlan", vlan.clone()), ("role", role)]),
                    Vec::new(),
                    &reads,
                );
            }
        }
    }
    let Some(before) = input.before else { return };
    for (dev, t) in before {
        for r in rows(t, "stp_root") {
            if !this_is_root(r) {
                continue;
            }
            // `dev` was the root of this VLAN last time.
            let vlan = vlan_key(get(r, "vlan"));
            let was = get(r, "root_id").to_ascii_lowercase();
            out.ran("x.stp_root_moved");
            let now_root = roots.get(&vlan).and_then(|m| m.keys().next().cloned());
            if let Some(now_root) = now_root.filter(|n| n != &was) {
                let new_dev = is_root
                    .get(&vlan)
                    .map(|(d, _)| (*d).clone())
                    .unwrap_or_else(|| "a device outside this scope".into());
                let mine = input.now.get(dev).and_then(|t| root_of(t, &vlan));
                let current_priority = mine
                    .map(|r| get(r, "priority").to_string())
                    .or_else(|| priority.get(&vlan).cloned())
                    .unwrap_or_default();
                let target = crate::parse::number(&current_priority)
                    .map(|p| (((p as i64 - 4096).max(0)) / 4096 * 4096).to_string())
                    .unwrap_or_default();
                // The previous run's root, and what this run says: the new
                // root's own row, or else a row that names it.
                let mut reads = vec![earlier(dev, "stp_root", r)];
                if let Some((d, nr)) = is_root.get(&vlan).or_else(|| {
                    roots
                        .get(&vlan)
                        .and_then(|m| m.get(&now_root))
                        .and_then(|v| v.first())
                }) {
                    reads.push(row_of(d, "stp_root", nr));
                }
                if let Some(m) = mine {
                    reads.push(row_of(dev, "stp_root", m));
                }
                out.add(
                    "x.stp_root_moved",
                    dev,
                    f(&[
                        ("vlan", vlan.clone()),
                        ("was", was.clone()),
                        ("now", now_root.clone()),
                        ("new_root", new_dev),
                        ("priority", target),
                    ]),
                    vec![
                        format!("previous run: {dev} was the root ({was})"),
                        format!("now: the root is {now_root}"),
                    ],
                    &reads,
                );
            }
        }
    }
}

/// A spanning tree as a sentence calls it: `VLAN0010` is VLAN 10, `MST1`
/// an MST instance. With its number, to sort by.
fn tree_number(tree: &str) -> (bool, u32) {
    let t = tree.to_ascii_uppercase();
    let digits = t.trim_start_matches(|c: char| !c.is_ascii_digit());
    (t.starts_with("MST"), digits.parse().unwrap_or(0))
}

/// `VLAN 10`, `VLANs 10, 20 and 30`, `MST instance 1`.
fn trees_said(trees: &BTreeSet<(bool, u32)>) -> String {
    let said = |mst: bool, one: &str, many: &str| {
        let n: Vec<String> = trees
            .iter()
            .filter(|(m, _)| *m == mst)
            .map(|(_, n)| n.to_string())
            .collect();
        match n.as_slice() {
            [] => String::new(),
            [x] => format!("{one} {x}"),
            [most @ .., last] if n.len() <= 8 => format!("{many} {} and {last}", most.join(", ")),
            _ => format!("{many} {} and {} more", n[..8].join(", "), n.len() - 8),
        }
    };
    [
        said(false, "VLAN", "VLANs"),
        said(true, "MST instance", "MST instances"),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" and ")
}

/// One cable, or one port-channel, between two switches that both see it:
/// the port at each end as spanning tree names it.
pub(crate) type Joint<'t> = (Port, Port, &'t str, &'t TableRow);

/// The cables between switches read this run that a neighbour table names
/// both ends of. The diagram's own links are left out: a line drawn to a
/// port that has moved since would close a ring that is not there.
fn cabled<'t>(input: &Input<'t>) -> Vec<Joint<'t>> {
    let mut out: Vec<Joint<'t>> = Vec::new();
    let mut seen = BTreeSet::new();
    let as_tree = |dev: &str, t: &DeviceTables, port: &str| {
        (
            dev.to_string(),
            canon_port(bundle_of(t, port).unwrap_or(port)),
        )
    };
    for (dev, t) in input.now {
        for n in rows(t, "neighbors") {
            let (here, there) = (get(n, "local_port"), get(n, "remote_port"));
            let Some(peer) = peer_named(input, get(n, "remote")) else {
                continue;
            };
            if here.trim().is_empty() || there.trim().is_empty() {
                continue;
            }
            let (a, b) = (
                as_tree(dev, t, here),
                as_tree(&peer, &input.now[&peer], there),
            );
            // A switch cabled to itself hears itself, on another port.
            if a == b {
                continue;
            }
            let key = if a < b {
                (a.clone(), b.clone())
            } else {
                (b.clone(), a.clone())
            };
            if seen.insert(key) {
                out.push((a, b, dev, n));
            }
        }
    }
    out
}

/// What a port on a ring is joined to: the port at the other end of the
/// cable. Two switches heard on one port (a hub between them) are one
/// segment with it.
pub(crate) fn segments(cables: &[(&Port, &Port)]) -> Vec<BTreeSet<Port>> {
    let mut out: Vec<BTreeSet<Port>> = Vec::new();
    for (a, b) in cables {
        let mut joined: BTreeSet<Port> = [(*a).clone(), (*b).clone()].into();
        out.retain(|s| {
            let same = s.contains(*a) || s.contains(*b);
            if same {
                joined.extend(s.iter().cloned());
            }
            !same
        });
        out.push(joined);
    }
    out.sort();
    out
}

/// The rings among the segments: each a list of ports in the order a frame
/// goes round, in by one and out by the next. A ring is found where a port
/// joins a switch and a segment that are joined already.
pub(crate) fn rings(segments: &[BTreeSet<Port>]) -> Vec<Vec<Port>> {
    // The forest so far: (switch, port, segment), one for each port put in.
    let mut forest: Vec<(&str, &Port, usize)> = Vec::new();
    let mut out = Vec::new();
    for (i, segment) in segments.iter().enumerate() {
        for port in segment {
            // From this port's switch to this segment, by what is in the
            // forest: at a switch, out by a port; at a segment, in by one.
            let mut way: Vec<(Vec<&Port>, &str)> = vec![(Vec::new(), port.0.as_str())];
            let mut been: BTreeSet<&str> = [port.0.as_str()].into();
            let mut ring = None;
            'search: while let Some((ports, at)) = way.pop() {
                for (_, by, onto) in forest.iter().filter(|(d, _, _)| *d == at) {
                    if *onto == i {
                        let mut r = ports.clone();
                        r.push(by);
                        ring = Some(r);
                        break 'search;
                    }
                    for (next, into, _) in forest.iter().filter(|(_, _, s)| s == onto) {
                        if been.insert(next) {
                            let mut p = ports.clone();
                            p.extend([*by, *into]);
                            way.push((p, next));
                        }
                    }
                }
            }
            match ring {
                Some(r) => out.push(r.into_iter().chain([port]).cloned().collect()),
                None => forest.push((port.0.as_str(), port, i)),
            }
        }
    }
    out
}

/// A ring of switches with no port blocked on it. Spanning tree leaves one
/// port of every ring blocked, so one whose every port forwards carries a
/// broadcast round without end: BPDUs are filtered on it, or are not heard
/// both ways. Concluded only where the state of every port of the ring was
/// read, on every switch of it, and each cable of it is named by a switch's
/// own neighbour table.
fn bridging_loops(out: &mut Out<'_>, input: &Input<'_>) {
    const ID: &str = "x.bridging_loop";
    let state = |r: &TableRow| get(r, "state").to_ascii_lowercase();
    // Tree → port → its row.
    let mut trees: BTreeMap<&str, BTreeMap<Port, &TableRow>> = BTreeMap::new();
    for (dev, t) in input.now {
        for r in rows(t, "stp_ports") {
            trees
                .entry(get(r, "tree"))
                .or_default()
                .insert((dev.clone(), canon_port(get(r, "port"))), r);
        }
    }
    if trees.is_empty() {
        return;
    }
    let cables = cabled(input);
    // Ruled out only where every way round was read: each cable's far side,
    // and each VLAN a switch carries.
    let gaps = crate::rings::gaps(ID, input.now, &cables);
    if gaps.is_empty() {
        out.ran(ID);
    }
    out.gaps.extend(gaps);
    // Ring, as its ports in one order → the trees it is open in, and the
    // ring as it is gone round.
    type Found = (BTreeSet<(bool, u32)>, Vec<Port>, String);
    let mut found: BTreeMap<Vec<Port>, Found> = BTreeMap::new();
    for (tree, ports) in &trees {
        let forwards = |p: &Port| ports.get(p).is_some_and(|r| state(r) == "forwarding");
        let open: Vec<(&Port, &Port)> = cables
            .iter()
            .filter(|(a, b, ..)| forwards(a) && forwards(b))
            .map(|(a, b, ..)| (a, b))
            .collect();
        for ring in rings(&segments(&open)) {
            let mut key = ring.clone();
            key.sort();
            found
                .entry(key)
                .or_insert_with(|| (BTreeSet::new(), ring, tree.to_string()))
                .0
                .insert(tree_number(tree));
        }
    }
    for (on, (open_in, ring, tree)) in &found {
        let row = |p: &Port| trees[tree.as_str()][p];
        let name = |p: &Port| get(row(p), "port").to_string();
        let role = |p: &Port| get(row(p), "role").to_ascii_lowercase();
        let of_ring: Vec<&Joint<'_>> = cables
            .iter()
            .filter(|(a, b, ..)| on.contains(a) && on.contains(b))
            .collect();
        // On a cable whose BPDUs are heard one end is the designated port
        // and the other is not. Both designated is where they are not: the
        // end on the lower switch is the one that should have blocked.
        let lower = |d: &str| {
            let r = input.roles.get(d).map(|r| r.to_ascii_lowercase());
            r.is_some_and(|r| r.contains("access") || r.contains("edge"))
        };
        let unheard = of_ring
            .iter()
            .find(|(a, b, ..)| role(a) == "designated" && role(b) == "designated")
            .map(|(a, b, ..)| {
                if lower(&b.0) && !lower(&a.0) {
                    (b, a)
                } else {
                    (a, b)
                }
            });
        let Some((here, there)) = unheard.or_else(|| of_ring.first().map(|(a, b, ..)| (a, b)))
        else {
            continue;
        };
        let mut names: Vec<&str> = Vec::new();
        for p in ring {
            if !names.contains(&p.0.as_str()) {
                names.push(&p.0);
            }
        }
        let round = match names.as_slice() {
            [one] => format!("{one} and back to {one}"),
            many => format!("{} and back to {}", many.join(", "), many[0]),
        };
        let vlans = trees_said(open_in);
        let evidence = of_ring
            .iter()
            .map(|(a, b, ..)| {
                format!(
                    "{} {} ({} {}) to {} {} ({} {})",
                    a.0,
                    name(a),
                    role(a),
                    state(row(a)),
                    b.0,
                    name(b),
                    role(b),
                    state(row(b))
                )
            })
            .collect();
        let mut reads: Vec<Read<'_>> = on
            .iter()
            .filter_map(|p| input.now.get_key_value(&p.0).map(|(d, _)| (d, row(p))))
            .map(|(d, r)| row_of(d, "stp_ports", r))
            .collect();
        reads.extend(of_ring.iter().map(|(_, _, d, n)| row_of(d, "neighbors", n)));
        let id = out.add(
            ID,
            &here.0,
            f(&[
                ("port", name(here)),
                ("peer", there.0.clone()),
                ("peer_port", name(there)),
                ("ring", round),
                ("vlans", vlans),
                (
                    "unheard",
                    unheard
                        .map(|_| {
                            format!(
                                " Both ends of the link from {} {} to {} {} are designated ports, which is so only where neither hears the other's BPDUs.",
                                here.0,
                                name(here),
                                there.0,
                                name(there)
                            )
                        })
                        .unwrap_or_default(),
                ),
            ]),
            evidence,
            &reads,
        );
        if let Some(id) = id {
            out.open_rings
                .entry(id)
                .or_default()
                .extend(on.iter().cloned());
        }
    }
}

fn gateways(out: &mut Out<'_>, input: &Input<'_>) {
    // Group → (device, state, the row).
    type Member<'t> = (&'t String, String, &'t TableRow);
    let mut groups: BTreeMap<String, Vec<Member<'_>>> = BTreeMap::new();
    for (dev, t) in input.now {
        for r in rows(t, "fhrp") {
            let key = if get(r, "vip").is_empty() {
                format!("{}/{}", canon_port(get(r, "interface")), get(r, "group"))
            } else {
                get(r, "vip").to_string()
            };
            groups
                .entry(key)
                .or_default()
                .push((dev, get(r, "state").to_ascii_lowercase(), r));
        }
    }
    for (vip, members) in &groups {
        out.ran("x.fhrp_split");
        out.ran("x.fhrp_no_active");
        let active: Vec<&Member<'_>> = members
            .iter()
            .filter(|(_, s, _)| s == "active" || s == "master")
            .collect();
        let first = members[0].2;
        let vlan = canon_port(get(first, "interface"))
            .trim_start_matches("vlan")
            .to_string();
        let fields = |devs: String| {
            f(&[
                ("vip", vip.clone()),
                ("group", get(first, "group").into()),
                ("interface", get(first, "interface").into()),
                ("vlan", vlan.clone()),
                ("devices", devs),
            ])
        };
        let reads: Vec<Read<'_>> = members
            .iter()
            .map(|(d, _, r)| row_of(d, "fhrp", r))
            .collect();
        if active.len() > 1 {
            out.add(
                "x.fhrp_split",
                active[0].0,
                fields(
                    active
                        .iter()
                        .map(|(d, _, _)| d.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
                active.iter().map(|(d, s, _)| format!("{d}: {s}")).collect(),
                &reads,
            );
        } else if active.is_empty() && members.len() > 1 {
            out.add(
                "x.fhrp_no_active",
                members[0].0,
                fields(
                    members
                        .iter()
                        .map(|(d, _, _)| d.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
                members
                    .iter()
                    .map(|(d, s, _)| format!("{d}: {s}"))
                    .collect(),
                &reads,
            );
        }
    }
}

/// Virtual router MACs (HSRP v1/v2, VRRP): an address answering from one
/// of these on two boxes is the gateway, not a duplicate.
fn virtual_mac(m: &str) -> bool {
    let m: String = m
        .to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_hexdigit)
        .collect();
    m.starts_with("00000c07ac")
        || m.starts_with("00000c9ff")
        || m.starts_with("00005e0001")
        || m.starts_with("00005e0002")
}

fn addresses(out: &mut Out<'_>, input: &Input<'_>) {
    let vips: BTreeSet<String> = input
        .now
        .values()
        .flat_map(|t| rows(t, "fhrp").iter().map(|r| get(r, "vip").to_string()))
        .collect();
    let mut by_ip: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut seen_on: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // Address → the rows that put each of its MACs there.
    let mut read: BTreeMap<String, Vec<Read<'_>>> = BTreeMap::new();
    for (dev, t) in input.now {
        for r in rows(t, "arp") {
            let (ip, mac) = (get(r, "ip"), get(r, "mac").to_ascii_lowercase());
            if ip.is_empty()
                || mac.is_empty()
                || mac.contains("incomplete")
                || virtual_mac(&mac)
                || vips.contains(ip)
            {
                continue;
            }
            let mac: String = mac.chars().filter(char::is_ascii_hexdigit).collect();
            if by_ip.entry(ip.to_string()).or_default().insert(mac.clone()) {
                seen_on
                    .entry(ip.to_string())
                    .or_default()
                    .push(format!("{dev}: {ip} at {mac}"));
                read.entry(ip.to_string())
                    .or_default()
                    .push(row_of(dev, "arp", r));
            }
        }
    }
    if !by_ip.is_empty() {
        out.ran("x.duplicate_ip");
    }
    for (ip, macs) in &by_ip {
        if macs.len() > 1 {
            let first = seen_on[ip][0].split(':').next().unwrap_or("").to_string();
            out.add(
                "x.duplicate_ip",
                &first,
                f(&[
                    ("ip", ip.clone()),
                    ("macs", macs.iter().cloned().collect::<Vec<_>>().join(", ")),
                ]),
                seen_on[ip].clone(),
                &read[ip],
            );
        }
    }
    let mut configured: BTreeMap<String, Vec<(&String, &TableRow)>> = BTreeMap::new();
    for (dev, t) in input.now {
        for r in rows(t, "ip_interfaces") {
            let ip = get(r, "ip");
            if ip.is_empty() || ip.eq_ignore_ascii_case("unassigned") || vips.contains(ip) {
                continue;
            }
            configured.entry(ip.to_string()).or_default().push((dev, r));
        }
    }
    if !configured.is_empty() {
        out.ran("x.ip_on_two_devices");
    }
    for (ip, on) in configured {
        let devs: BTreeSet<&String> = on.iter().map(|(d, _)| *d).collect();
        if devs.len() > 1 {
            let reads: Vec<Read<'_>> = on
                .iter()
                .map(|(d, r)| row_of(d, "ip_interfaces", r))
                .collect();
            out.add(
                "x.ip_on_two_devices",
                on[0].0,
                f(&[
                    ("ip", ip.clone()),
                    (
                        "where",
                        on.iter()
                            .map(|(d, r)| format!("{d} {}", get(r, "interface")))
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                ]),
                on.iter()
                    .map(|(d, r)| format!("{d} {}: {ip}", get(r, "interface")))
                    .collect(),
                &reads,
            );
        }
    }
}

fn drift(out: &mut Out<'_>, input: &Input<'_>) {
    for l in input.links {
        let (Some(ta), Some(tb)) = (input.now.get(&l.a), input.now.get(&l.b)) else {
            continue;
        };
        if rows(ta, "neighbors").is_empty() && rows(tb, "neighbors").is_empty() {
            continue;
        }
        out.ran("x.link_not_seen");
        let sees = |t: &DeviceTables, other: &str| {
            rows(t, "neighbors")
                .iter()
                .any(|n| peer_named(input, get(n, "remote")).as_deref() == Some(other))
        };
        if !sees(ta, &l.b) && !sees(tb, &l.a) {
            out.add(
                "x.link_not_seen",
                &l.a,
                f(&[
                    ("port", l.a_port.clone()),
                    ("peer", l.b.clone()),
                    ("peer_port", l.b_port.clone()),
                ]),
                Vec::new(),
                &[whole(&l.a, "neighbors"), whole(&l.b, "neighbors")],
            );
        }
    }
    for (dev, t) in input.now {
        for n in rows(t, "neighbors") {
            let Some(peer) = peer_named(input, get(n, "remote")) else {
                continue;
            };
            out.ran("x.neighbor_not_drawn");
            let drawn = input
                .links
                .iter()
                .any(|l| (l.a == *dev && l.b == peer) || (l.b == *dev && l.a == peer));
            if !drawn && &peer != dev {
                // The peer's own rows that see this device back, where it has any.
                let mut reads = vec![row_of(dev, "neighbors", n)];
                reads.extend(sees_back(input, &peer, dev));
                out.add(
                    "x.neighbor_not_drawn",
                    dev,
                    f(&[
                        ("port", get(n, "local_port").into()),
                        ("peer", peer.clone()),
                        ("peer_port", get(n, "remote_port").into()),
                    ]),
                    Vec::new(),
                    &reads,
                );
            }
        }
    }
}

fn ospf(out: &mut Out<'_>, input: &Input<'_>) {
    let Some(before) = input.before else { return };
    for (dev, t) in before {
        let Some(now) = input.now.get(dev) else {
            continue;
        };
        for r in rows(t, "ospf") {
            if !get(r, "state").to_ascii_lowercase().starts_with("full") {
                continue;
            }
            out.ran("x.ospf_neighbor_lost");
            let id = get(r, "neighbor");
            let still = rows(now, "ospf").iter().any(|n| get(n, "neighbor") == id);
            if !still {
                out.add(
                    "x.ospf_neighbor_lost",
                    dev,
                    f(&[
                        ("neighbor", id.into()),
                        ("interface", get(r, "interface").into()),
                        ("address", get(r, "address").into()),
                    ]),
                    vec![format!(
                        "previous run: {id} FULL on {}",
                        get(r, "interface")
                    )],
                    &[earlier(dev, "ospf", r), whole(dev, "ospf")],
                );
            }
        }
    }
}

/// A VRF defined on three or more devices with explicit route targets: the
/// one whose targets differ from what most of the others use.
fn route_targets(out: &mut Out<'_>, input: &Input<'_>) {
    let mut by_vrf: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
    let mut read: BTreeMap<String, Vec<Read<'_>>> = BTreeMap::new();
    for (dev, t) in input.now {
        for r in rows(t, "vrf_rt") {
            let (vrf, im, ex) = (get(r, "vrf"), get(r, "import"), get(r, "export"));
            if !vrf.is_empty() && (!im.is_empty() || !ex.is_empty()) {
                by_vrf.entry(vrf.to_string()).or_default().push((
                    dev.clone(),
                    im.to_string(),
                    ex.to_string(),
                ));
                read.entry(vrf.to_string())
                    .or_default()
                    .push(row_of(dev, "vrf_rt", r));
            }
        }
    }
    for (vrf, defs) in by_vrf {
        if defs.len() < 3 {
            continue;
        }
        out.ran("x.vrf_rt_differs");
        let mut counts: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for (_, im, ex) in &defs {
            *counts.entry((im.as_str(), ex.as_str())).or_default() += 1;
        }
        let Some((usual, n)) = counts
            .iter()
            .max_by_key(|(_, n)| **n)
            .map(|(k, n)| (*k, *n))
        else {
            continue;
        };
        // Only a clear majority says which one is odd.
        if n * 2 <= defs.len() {
            continue;
        }
        for (dev, im, ex) in defs
            .iter()
            .filter(|(_, im, ex)| (im.as_str(), ex.as_str()) != usual)
        {
            out.add(
                "x.vrf_rt_differs",
                dev,
                f(&[
                    ("vrf", vrf.clone()),
                    ("rt_import", im.clone()),
                    ("rt_export", ex.clone()),
                    ("usual_import", usual.0.into()),
                    ("usual_export", usual.1.into()),
                    ("others", n.to_string()),
                ]),
                vec![
                    format!("{dev} vrf context {vrf}: route-target import {im}, export {ex}"),
                    format!("{n} other devices: import {}, export {}", usual.0, usual.1),
                ],
                &read[&vrf],
            );
        }
    }
}

/// An access list whose deny, with hits, matches exactly what a later
/// line permits: the permit never sees that traffic. Lines are compared as
/// the device expanded them (object groups as addresses), and only exactly
/// equal matches count, so nothing is guessed about overlaps.
fn acl_order(out: &mut Out<'_>, input: &Input<'_>) {
    for (dev, t) in input.now {
        let entries = rows(t, "acl_entries");
        if entries.is_empty() {
            continue;
        }
        out.ran("x.acl_deny_before_permit");
        let num = |r: &BTreeMap<String, String>| get(r, "line").parse::<u32>().unwrap_or(0);
        for d in entries.iter().filter(|r| {
            get(r, "action") == "deny" && get(r, "hits").parse::<u64>().unwrap_or(0) > 0
        }) {
            let m = get(d, "match");
            if m.contains("object") || m.starts_with("ip any any") {
                continue;
            }
            if let Some(p) = entries.iter().find(|r| {
                get(r, "acl") == get(d, "acl")
                    && get(r, "action") == "permit"
                    && num(r) > num(d)
                    && get(r, "match") == m
            }) {
                out.add(
                    "x.acl_deny_before_permit",
                    dev,
                    f(&[
                        ("acl", get(d, "acl").into()),
                        ("deny_line", get(d, "line").into()),
                        ("permit_line", get(p, "line").into()),
                        ("match", m.into()),
                        ("hits", get(d, "hits").into()),
                    ]),
                    vec![
                        format!(
                            "{dev} access-list {} line {} deny {m} (hitcnt={})",
                            get(d, "acl"),
                            get(d, "line"),
                            get(d, "hits")
                        ),
                        format!(
                            "{dev} access-list {} line {} permit {m}",
                            get(p, "acl"),
                            get(p, "line")
                        ),
                    ],
                    &[row_of(dev, "acl_entries", d), row_of(dev, "acl_entries", p)],
                );
            }
        }
    }
}

/// `a.b.c.d/len` as its network and length.
fn ipv4_net(s: &str) -> Option<(u32, u32)> {
    let (ip, len) = s.trim().split_once('/')?;
    let ip: std::net::Ipv4Addr = ip.parse().ok()?;
    let len: u32 = len.parse().ok().filter(|l| *l <= 32)?;
    Some((u32::from(ip), len))
}

fn in_net(ip: u32, (net, len): (u32, u32)) -> bool {
    let mask = if len == 0 { 0 } else { u32::MAX << (32 - len) };
    ip & mask == net & mask
}

/// A destination NAT rule whose original address is in none of its zone's
/// subnets: no packet arriving in that zone is addressed to it.
fn nat_rules(out: &mut Out<'_>, input: &Input<'_>) {
    for (dev, t) in input.now {
        for r in rows(t, "nat_rules") {
            let (dst, zone, to_ip) = (
                get(r, "destination"),
                get(r, "to"),
                get(r, "translated_dst"),
            );
            let Ok(addr) = dst.trim().parse::<std::net::Ipv4Addr>() else {
                continue;
            };
            if to_ip.is_empty() || zone.is_empty() || zone == "any" {
                continue;
            }
            let in_zone: Vec<&TableRow> = rows(t, "interfaces")
                .iter()
                .filter(|i| get(i, "zone") == zone)
                .collect();
            let subnets: Vec<&str> = in_zone
                .iter()
                .flat_map(|i| get(i, "ip").split([' ', ',']))
                .filter(|s| s.contains('/'))
                .collect();
            let mut reads = vec![row_of(dev, "nat_rules", r)];
            reads.extend(in_zone.iter().map(|i| row_of(dev, "interfaces", i)));
            let nets: Vec<(u32, u32)> = subnets.iter().filter_map(|s| ipv4_net(s)).collect();
            if nets.is_empty() {
                continue;
            }
            out.ran("x.dnat_never_matches");
            // Traffic for the rule's port that arrives in its zone and leaves
            // by the same zone untranslated: the symptom, whatever the cause.
            let port = get(r, "port");
            if !port.is_empty() {
                let hairpin: Vec<&BTreeMap<String, String>> = rows(t, "fw_sessions")
                    .iter()
                    .filter(|s| {
                        get(s, "from") == zone
                            && get(s, "to") == zone
                            && get(s, "dport") == port
                            && get(s, "translated_dst") == get(s, "dst")
                    })
                    .collect();
                if !rows(t, "fw_sessions").is_empty() {
                    out.ran("x.service_not_translated");
                }
                if let Some(first) = hairpin.first() {
                    let mut seen = reads.clone();
                    seen.extend(
                        hairpin
                            .iter()
                            .take(3)
                            .map(|h| row_of(dev, "fw_sessions", h)),
                    );
                    out.add(
                        "x.service_not_translated",
                        dev,
                        f(&[
                            ("rule", get(r, "name").into()),
                            ("destination", dst.into()),
                            ("seen_dst", get(first, "dst").into()),
                            ("port", port.into()),
                            ("zone", zone.into()),
                            ("state", get(first, "state").into()),
                            ("count", hairpin.len().to_string()),
                            ("translated_dst", to_ip.into()),
                        ]),
                        hairpin
                            .iter()
                            .take(3)
                            .map(|s| {
                                format!(
                                    "{dev} session {}→{} to {}:{} {}",
                                    get(s, "from"),
                                    get(s, "to"),
                                    get(s, "dst"),
                                    get(s, "dport"),
                                    get(s, "state")
                                )
                            })
                            .collect(),
                        &seen,
                    );
                }
            }
            if !nets.iter().any(|n| in_net(u32::from(addr), *n)) {
                out.add(
                    "x.dnat_never_matches",
                    dev,
                    f(&[
                        ("rule", get(r, "name").into()),
                        ("destination", dst.into()),
                        ("zone", zone.into()),
                        ("subnets", subnets.join(", ")),
                        ("translated_dst", to_ip.into()),
                    ]),
                    vec![
                        format!(
                            "{dev} NAT rule {}: destination {dst} → {to_ip}, zone {zone}",
                            get(r, "name")
                        ),
                        format!("zone {zone} subnets: {}", subnets.join(", ")),
                    ],
                    &reads,
                );
            }
        }
    }
}

/// A site-to-site peer the configuration names (a tunnel group named by
/// the peer's address) with no IKE security association up: the tunnel is
/// down, whatever the reason. Judged only where the device answered both
/// the tunnel groups and its security associations.
fn vpn_peers(out: &mut Out<'_>, input: &Input<'_>) {
    for (dev, t) in input.now {
        if !t.contains_key("vpn_peers") || !t.contains_key("vpn_sas") {
            continue;
        }
        let peers: BTreeSet<&str> = rows(t, "vpn_peers")
            .iter()
            .map(|r| get(r, "peer"))
            .filter(|p| p.parse::<std::net::Ipv4Addr>().is_ok())
            .collect();
        if peers.is_empty() {
            continue;
        }
        out.ran("x.vpn_peer_no_sa");
        let sas = rows(t, "vpn_sas");
        let ready = |s: &str| {
            matches!(
                s.to_ascii_uppercase().as_str(),
                "READY" | "MM_ACTIVE" | "AM_ACTIVE" | "UP-ACTIVE" | "ACTIVE"
            )
        };
        for peer in peers {
            let with: Vec<&BTreeMap<String, String>> =
                sas.iter().filter(|s| get(s, "remote") == peer).collect();
            if with.iter().any(|s| ready(get(s, "state"))) {
                continue;
            }
            let state = with
                .first()
                .map(|s| get(s, "state").to_string())
                .unwrap_or_default();
            let seen = if state.is_empty() {
                " (none at all)".to_string()
            } else {
                format!(" (one is stuck in {state})")
            };
            out.add(
                "x.vpn_peer_no_sa",
                dev,
                f(&[
                    ("peer", peer.to_string()),
                    ("state", state.clone()),
                    ("seen", seen),
                ]),
                vec![
                    format!("{dev}: tunnel-group {peer} type ipsec-l2l"),
                    format!(
                        "{dev}: IKE SAs up: {}",
                        sas.iter()
                            .filter(|s| ready(get(s, "state")))
                            .map(|s| get(s, "remote"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ],
                &[whole(dev, "vpn_peers"), whole(dev, "vpn_sas")],
            );
        }
    }
}

/// An interface with an address that has no link. A firewall lists its
/// address and its state on separate rows (PAN-OS's logical and hardware
/// sections) or on one (an ASA's brief), so the rows of one port are read
/// together; a port that is shut, or has no address, is not judged.
fn addressed_ports(out: &mut Out<'_>, input: &Input<'_>) {
    for (dev, t) in input.now {
        // Port → its name, address, state and zone, and the rows they came from.
        type Port<'t> = (String, String, String, String, Vec<&'t TableRow>);
        let mut ports: BTreeMap<String, Port<'_>> = BTreeMap::new();
        for r in rows(t, "interfaces") {
            let e = ports.entry(canon_port(get(r, "port"))).or_insert_with(|| {
                (
                    get(r, "port").to_string(),
                    String::new(),
                    String::new(),
                    String::new(),
                    Vec::new(),
                )
            });
            e.4.push(r);
            let ip = get(r, "ip");
            if e.1.is_empty()
                && ip
                    .split('/')
                    .next()
                    .is_some_and(|a| a.parse::<std::net::Ipv4Addr>().is_ok())
            {
                e.1 = ip.to_string();
            }
            if e.2.is_empty() && !get(r, "status").is_empty() {
                e.2 = get(r, "status").to_ascii_lowercase();
            }
            if e.3.is_empty() && !get(r, "zone").is_empty() {
                e.3 = get(r, "zone").to_string();
            }
        }
        for (port, ip, status, zone, read) in ports.values() {
            if ip.is_empty() || status.is_empty() {
                continue;
            }
            out.ran("x.addressed_port_down");
            // `down`, or PAN-OS's `down(autoneg)`; not `admin-down`.
            if status.starts_with("down") {
                let reads: Vec<Read<'_>> =
                    read.iter().map(|r| row_of(dev, "interfaces", r)).collect();
                out.add(
                    "x.addressed_port_down",
                    dev,
                    f(&[
                        ("port", port.clone()),
                        ("ip", ip.clone()),
                        ("status", status.clone()),
                        ("zone", zone.clone()),
                    ]),
                    Vec::new(),
                    &reads,
                );
            }
        }
    }
}

/// A neighbour's platform that is a Cisco access point.
pub(crate) fn is_access_point(platform: &str) -> bool {
    let p = platform.to_ascii_uppercase();
    p.contains("AIR-") || (p.contains("C91") && p.contains("AX")) || p.contains("CW91")
}

/// An access point a switch sees over CDP that no controller in the run
/// has registered: it is powered and on the network, but serves no one.
/// Judged only where a controller answered its access point list.
fn access_points(out: &mut Out<'_>, input: &Input<'_>) {
    let controllers: Vec<(&String, &DeviceTables)> = input
        .now
        .iter()
        .filter(|(_, t)| !rows(t, "aps").is_empty())
        .collect();
    let Some((controller, _)) = controllers.first() else {
        return;
    };
    let registered = |ap: &str| {
        controllers.iter().find_map(|(c, t)| {
            rows(t, "aps")
                .iter()
                .find(|r| get(r, "name").eq_ignore_ascii_case(ap))
                .map(|r| (*c, r))
        })
    };
    for (dev, t) in input.now {
        for n in rows(t, "neighbors")
            .iter()
            .filter(|n| is_access_point(get(n, "platform")))
        {
            out.ran("x.ap_not_joined");
            let ap = get(n, "remote")
                .split(['.', '('])
                .next()
                .unwrap_or_default();
            let mut reads = vec![row_of(dev, "neighbors", n)];
            let state = match registered(ap) {
                Some((_, r)) if get(r, "state").eq_ignore_ascii_case("registered") => continue,
                Some((c, r)) => {
                    reads.push(row_of(c, "aps", r));
                    format!("in state {}", get(r, "state"))
                }
                None => {
                    // Every controller's list was read, and none has it.
                    reads.extend(controllers.iter().map(|(c, _)| whole(c, "aps")));
                    "not registered".to_string()
                }
            };
            out.add(
                "x.ap_not_joined",
                controller,
                f(&[
                    ("ap", ap.to_string()),
                    ("switch", dev.clone()),
                    ("port", get(n, "local_port").into()),
                    ("platform", get(n, "platform").into()),
                    ("state", state),
                ]),
                vec![format!(
                    "{dev} {}: CDP neighbour {ap} ({})",
                    get(n, "local_port"),
                    get(n, "platform")
                )],
                &reads,
            );
        }
    }
}

fn helpers(out: &mut Out<'_>, input: &Input<'_>) {
    for (dev, t) in input.now {
        let helped: BTreeMap<String, String> = rows(t, "helpers")
            .iter()
            .filter(|r| !get(r, "helper").is_empty())
            .map(|r| {
                (
                    canon_port(get(r, "interface")),
                    get(r, "helper").to_string(),
                )
            })
            .collect();
        if helped.is_empty() {
            continue;
        }
        out.ran("x.dhcp_helper_missing");
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for h in helped.values() {
            *counts
                .entry(h.split(',').next().unwrap_or(h).trim())
                .or_default() += 1;
        }
        let common = counts
            .iter()
            .max_by_key(|(_, n)| **n)
            .map(|(h, _)| h.to_string())
            .unwrap_or_default();
        for r in rows(t, "ip_interfaces") {
            let name = canon_port(get(r, "interface"));
            let Some(vlan) = name.strip_prefix("vlan") else {
                continue;
            };
            if get(r, "ip").is_empty()
                || get(r, "ip").eq_ignore_ascii_case("unassigned")
                || helped.contains_key(&name)
                || !up(get(r, "status"))
            {
                continue;
            }
            // Only a VLAN with access ports up in it has clients asking.
            let clients: Vec<&TableRow> = rows(t, "interfaces")
                .iter()
                .filter(|i| get(i, "vlan") == vlan && up(get(i, "status")))
                .collect();
            if clients.is_empty() {
                continue;
            }
            let mut reads = vec![row_of(dev, "ip_interfaces", r), whole(dev, "helpers")];
            reads.extend(clients.iter().map(|i| row_of(dev, "interfaces", i)));
            out.add(
                "x.dhcp_helper_missing",
                dev,
                f(&[
                    ("interface", get(r, "interface").into()),
                    ("vlan", vlan.into()),
                    ("helper", common.clone()),
                    ("clients", clients.len().to_string()),
                ]),
                vec![format!("other SVIs on {dev} relay to {common}")],
                &reads,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_in_every_spelling_are_one() {
        assert_eq!(canon_port("GigabitEthernet1/0/1"), canon_port("Gi1/0/1"));
        assert_eq!(canon_port("Ethernet1/49"), canon_port("Eth1/49"));
        assert_eq!(canon_port("TenGigabitEthernet1/1/1"), "te1/1/1");
        assert_eq!(canon_port("Port-channel10"), canon_port("Po10"));
        assert_eq!(canon_port("Vlan10"), "vlan10");
        assert_ne!(canon_port("Gi1/0/1"), canon_port("Gi1/0/10"));
    }

    fn row(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn found(now: &BTreeMap<String, DeviceTables>, links: &[TopoLink], id: &str) -> Vec<Finding> {
        let lib = crate::Library::embedded();
        let roles = BTreeMap::new();
        let sources = BTreeMap::new();
        run(
            &lib.analyses,
            &Input {
                now,
                before: None,
                links,
                roles: &roles,
                sources: &sources,
                before_sources: None,
            },
        )
        .0
        .into_iter()
        .filter(|f| f.check == id)
        .collect()
    }

    fn tables(t: &[(&str, Vec<BTreeMap<String, String>>)]) -> DeviceTables {
        t.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    /// An LLDP neighbour's port id is its port, unless it is an interface
    /// index or a MAC address: then the description names it, where it
    /// reads as a port. What the neighbour lists as its ports settles it.
    #[test]
    fn a_neighbours_port_is_whichever_name_it_goes_by() {
        let port = |id: &str, said: &str, lists: &[&str]| {
            let mut now: BTreeMap<String, DeviceTables> = [
                (
                    "SW1".to_string(),
                    tables(&[(
                        "neighbors",
                        vec![row(&[
                            ("local_port", "Gi1/0/1"),
                            ("remote", "SW2.example.test"),
                            ("remote_port", id),
                            (PORT_DESCRIPTION, said),
                        ])],
                    )]),
                ),
                (
                    "SW2".to_string(),
                    tables(&[(
                        "interfaces",
                        lists.iter().map(|p| row(&[("port", p)])).collect(),
                    )]),
                ),
            ]
            .into();
            settle_neighbour_ports(&mut now);
            let n = now["SW1"]["neighbors"][0].clone();
            assert!(!n.contains_key(PORT_DESCRIPTION), "{n:?}");
            n["remote_port"].clone()
        };
        // Its ports were not read.
        for (id, said, is) in [
            ("Gi1/0/24", "uplink to SW1", "Gi1/0/24"),
            ("Gi1/0/24", "Gi1/0/3", "Gi1/0/24"),
            ("502", "ge-0/0/0.0", "ge-0/0/0.0"),
            ("502", "to the core", "502"),
            ("502", "", "502"),
            ("94f1.2879.5555", "13", "13"),
            ("00:4e:35:c5:d2:2e", "eth0", "eth0"),
            ("00:4e:35:c5:d2:2e", "WAN PORT", "00:4e:35:c5:d2:2e"),
        ] {
            assert_eq!(port(id, said, &[]), is, "{id} / {said}");
        }
        // They were: a port of its own is its port, whatever it looks like.
        assert_eq!(port("13", "24", &["13", "24"]), "13");
        assert_eq!(port("rmt-7", "ge-0/0/0", &["ge-0/0/0"]), "ge-0/0/0");
        assert_eq!(
            port("Gi1/0/24", "Gi1/0/3", &["Gi1/0/24", "Gi1/0/3"]),
            "Gi1/0/24"
        );
    }

    /// A switch as the loop check reads it: its ports' states in the trees
    /// given, and who it hears on each.
    fn bridge(ports: &[(&str, &str, &str, &str)], hears: &[(&str, &str, &str)]) -> DeviceTables {
        tables(&[
            ("vlans", vec![row(&[("vlan", "10")])]),
            (
                "stp_ports",
                ports
                    .iter()
                    .map(|(tree, port, role, state)| {
                        row(&[
                            ("tree", tree),
                            ("port", port),
                            ("role", role),
                            ("state", state),
                        ])
                    })
                    .collect(),
            ),
            (
                "neighbors",
                hears
                    .iter()
                    .map(|(here, who, there)| {
                        row(&[
                            ("local_port", here),
                            ("remote", who),
                            ("remote_port", there),
                        ])
                    })
                    .collect(),
            ),
        ])
    }

    /// Three switches in a ring, C's port to B in the role and state given.
    fn triangle(role: &str, state: &str) -> BTreeMap<String, DeviceTables> {
        let d = ("designated", "forwarding");
        [
            (
                "A".to_string(),
                bridge(
                    &[
                        ("VLAN0010", "GigabitEthernet0/1", d.0, d.1),
                        ("VLAN0010", "GigabitEthernet0/2", d.0, d.1),
                    ],
                    &[("Gi0/1", "B", "Gi0/1"), ("Gi0/2", "C", "Gi0/1")],
                ),
            ),
            (
                "B".to_string(),
                bridge(
                    &[
                        ("VLAN0010", "GigabitEthernet0/1", "root", "forwarding"),
                        ("VLAN0010", "GigabitEthernet0/2", d.0, d.1),
                    ],
                    &[("Gi0/1", "A", "Gi0/1"), ("Gi0/2", "C", "Gi0/2")],
                ),
            ),
            (
                "C".to_string(),
                bridge(
                    &[
                        ("VLAN0010", "GigabitEthernet0/1", "root", "forwarding"),
                        ("VLAN0010", "GigabitEthernet0/2", role, state),
                    ],
                    &[("Gi0/1", "A", "Gi0/2"), ("Gi0/2", "B", "Gi0/2")],
                ),
            ),
        ]
        .into()
    }

    const LOOP: &str = "x.bridging_loop";

    /// A ring whose every port forwards is a loop, found once, at the cable
    /// whose two ends both think they lead away from the root.
    #[test]
    fn a_ring_with_nothing_blocked_is_a_loop() {
        let now = triangle("designated", "forwarding");
        let f = found(&now, &[], LOOP);
        assert_eq!(f.len(), 1, "{f:#?}");
        assert_eq!(
            (
                f[0].fields["port"].as_str(),
                f[0].fields["peer_port"].as_str()
            ),
            ("GigabitEthernet0/2", "GigabitEthernet0/2")
        );
        assert!(
            ["A", "B", "C"]
                .iter()
                .all(|d| f[0].fields["ring"].contains(d))
                && f[0].says.contains("in VLAN 10,")
                && f[0].says.contains("neither hears the other's BPDUs"),
            "{}",
            f[0].says
        );
        assert_eq!(f[0].evidence.len(), 3, "{:?}", f[0].evidence);
    }

    /// One blocked port anywhere on it, in any state that does not forward,
    /// is what a ring should have; and a ring some part of which was not
    /// read, or that only the drawing closes, is not called one.
    #[test]
    fn a_ring_that_is_blocked_or_not_read_whole_is_no_loop() {
        for (role, state) in [
            ("alternate", "blocking"),
            ("designated", "listening"),
            ("designated", "learning"),
            ("root", "broken"),
        ] {
            assert!(
                found(&triangle(role, state), &[], LOOP).is_empty(),
                "{state}"
            );
        }
        // B did not say its ports' states.
        let mut now = triangle("designated", "forwarding");
        now.get_mut("B").unwrap().remove("stp_ports");
        assert!(found(&now, &[], LOOP).is_empty());
        // Neither end of one cable hears the other: it may have moved.
        let mut now = triangle("designated", "forwarding");
        for d in ["B", "C"] {
            now.get_mut(d)
                .unwrap()
                .get_mut("neighbors")
                .unwrap()
                .retain(|n| get(n, "local_port") != "Gi0/2");
        }
        let drawn = [TopoLink {
            a: "B".into(),
            a_port: "Gi0/2".into(),
            b: "C".into(),
            b_port: "Gi0/2".into(),
        }];
        assert!(found(&now, &drawn, LOOP).is_empty());
        // The ring's third cable carries another VLAN.
        let mut now = triangle("designated", "forwarding");
        for d in ["B", "C"] {
            for r in now.get_mut(d).unwrap().get_mut("stp_ports").unwrap() {
                if get(r, "port") == "GigabitEthernet0/2" {
                    r.insert("tree".into(), "VLAN0020".into());
                }
            }
        }
        assert!(found(&now, &[], LOOP).is_empty());
    }

    /// Why the check does not say it ran, by device; nothing where it does.
    fn unsettled(now: &BTreeMap<String, DeviceTables>) -> Vec<(String, String)> {
        let lib = crate::Library::embedded();
        let (roles, sources) = (BTreeMap::new(), BTreeMap::new());
        let judged = judge(
            &lib.analyses,
            &Input {
                now,
                before: None,
                links: &[],
                roles: &roles,
                sources: &sources,
                before_sources: None,
            },
        );
        assert_eq!(judged.gaps.is_empty(), judged.passed.contains(LOOP));
        judged.gaps.into_iter().map(|g| (g.device, g.why)).collect()
    }

    fn trunk(ports: &[&str], allowed: &str) -> Vec<BTreeMap<String, String>> {
        ports
            .iter()
            .map(|p| {
                row(&[
                    ("port", p),
                    ("mode", "trunk"),
                    ("allowed", allowed),
                    ("native", "1"),
                ])
            })
            .collect()
    }

    /// No loop is ruled out where a ring could go through what was not
    /// read, and the report says which port of which switch leaves it open.
    #[test]
    fn no_loop_is_ruled_out_where_a_ring_could_close_unseen() {
        let healthy = || triangle("alternate", "blocking");
        assert_eq!(unsettled(&healthy()), []);

        // A switch that did not say what its ports do.
        let mut now = healthy();
        now.get_mut("B").unwrap().remove("stp_ports");
        let why = unsettled(&now);
        assert!(
            why.iter()
                .any(|(d, w)| d == "B" && w.contains("was not read")),
            "{why:?}"
        );

        // C was not in the run: both the others lead to it.
        let mut now = healthy();
        now.remove("C");
        let why = unsettled(&now);
        assert_eq!(why.len(), 2, "{why:?}");
        assert!(why.iter().all(|(_, w)| w.contains("leads to C")), "{why:?}");
        // With one cable to it, a ring cannot go through it.
        for (table, field) in [("neighbors", "local_port"), ("stp_ports", "port")] {
            now.get_mut("B")
                .unwrap()
                .get_mut(table)
                .unwrap()
                .retain(|r| canon_port(get(r, field)) == "gi0/1");
        }
        assert_eq!(unsettled(&now), []);

        // Nobody was heard at all: not one cable is known.
        let mut now = healthy();
        for t in now.values_mut() {
            t.remove("neighbors");
        }
        assert!(!unsettled(&now).is_empty());

        // CDP is off on the cable between B and C alone, a trunk at each end.
        let mut now = triangle("designated", "forwarding");
        for d in ["B", "C"] {
            let t = now.get_mut(d).unwrap();
            t.get_mut("neighbors")
                .unwrap()
                .retain(|n| get(n, "local_port") != "Gi0/2");
            t.insert("switchport".into(), trunk(&["Gi0/1", "Gi0/2"], "10"));
        }
        let why = unsettled(&now);
        assert!(
            why.len() == 2 && why.iter().all(|(_, w)| w.contains("no neighbour is heard")),
            "{why:?}"
        );
        // Each is set for a host: a server on a trunk, taken at that word.
        for d in ["B", "C"] {
            for r in now.get_mut(d).unwrap().get_mut("stp_ports").unwrap() {
                if get(r, "port") == "GigabitEthernet0/2" {
                    r.insert("edge".into(), "portfast edge trunk mode".into());
                }
            }
        }
        assert_eq!(unsettled(&now), []);
    }

    /// C runs no spanning tree for VLAN 10 and carries it: every other port
    /// of the ring forwards in it, C drops no frame of it, and the VLAN it
    /// does have a tree for says nothing of that.
    #[test]
    fn a_vlan_a_switch_runs_no_tree_for_leaves_the_loop_open() {
        let both = |state: &str| {
            let mut now = triangle("alternate", state);
            for t in now.values_mut() {
                let twenty: Vec<_> = t["stp_ports"]
                    .iter()
                    .map(|r| {
                        let mut r = r.clone();
                        r.insert("tree".into(), "VLAN0020".into());
                        r
                    })
                    .collect();
                t.get_mut("stp_ports").unwrap().extend(twenty);
                t.get_mut("vlans").unwrap().push(row(&[("vlan", "20")]));
                t.insert("switchport".into(), trunk(&["Gi0/1", "Gi0/2"], "10,20"));
            }
            now
        };
        assert_eq!(unsettled(&both("blocking")), []);
        let mut now = both("blocking");
        let c = now.get_mut("C").unwrap();
        c.get_mut("stp_ports")
            .unwrap()
            .retain(|r| get(r, "tree") != "VLAN0010");
        let why = unsettled(&now);
        assert_eq!(why.len(), 1, "{why:?}");
        assert!(
            why[0].0 == "C"
                && why[0]
                    .1
                    .contains("VLAN 10, which the switch runs no spanning tree for"),
            "{why:?}"
        );
        // Its trunk to B does not carry the VLAN: there is no way round.
        now.get_mut("C").unwrap().insert(
            "switchport".into(),
            [trunk(&["Gi0/1"], "10,20"), trunk(&["Gi0/2"], "20")].concat(),
        );
        assert_eq!(unsettled(&now), []);
    }

    /// What is heard on a port and is no switch leaves nothing open; an
    /// unread switch on a port for hosts does.
    #[test]
    fn a_phone_or_a_router_is_no_part_of_a_ring() {
        let with = |remote: &str, platform: &str, capabilities: &str| {
            let mut now = triangle("alternate", "blocking");
            for d in ["A", "B"] {
                let t = now.get_mut(d).unwrap();
                t.get_mut("stp_ports").unwrap().push(row(&[
                    ("tree", "VLAN0010"),
                    ("port", "GigabitEthernet0/9"),
                    ("role", "designated"),
                    ("state", "forwarding"),
                ]));
                t.get_mut("neighbors").unwrap().push(row(&[
                    ("local_port", "Gi0/9"),
                    ("remote", remote),
                    ("remote_port", "Port 1"),
                    ("platform", platform),
                    ("capabilities", capabilities),
                ]));
            }
            unsettled(&now).len()
        };
        assert_eq!(
            with("SEP0200AABBCC01", "Cisco IP Phone 8841", "Host Phone"),
            0
        );
        assert_eq!(with("R-1", "cisco ISR4331/K9", "Router IGMP"), 0);
        assert_eq!(with("SW-MINI", "cisco WS-C2960C-8TC-L", "Switch IGMP"), 2);
    }

    /// Two cables between two switches are a ring, the members of one
    /// port-channel are one cable, and a cable from a switch to itself is a
    /// ring by itself.
    #[test]
    fn two_cables_are_a_ring_and_a_port_channel_is_one_cable() {
        let d = ("designated", "forwarding");
        let pair = |ports: &[(&str, &str)], bundle: bool| -> BTreeMap<String, DeviceTables> {
            ["A", "B"]
                .iter()
                .map(|me| {
                    let other = if *me == "A" { "B" } else { "A" };
                    let mut t = bridge(
                        &ports
                            .iter()
                            .map(|(tree, p)| (*tree, *p, d.0, d.1))
                            .collect::<Vec<_>>(),
                        &[("Gi0/1", other, "Gi0/1"), ("Gi0/2", other, "Gi0/2")],
                    );
                    if bundle {
                        t.insert(
                            "bundles".into(),
                            vec![row(&[("bundle", "Po1"), ("members", "Gi0/1, Gi0/2")])],
                        );
                    }
                    (me.to_string(), t)
                })
                .collect()
        };
        let two = pair(
            &[
                ("VLAN0010", "Gi0/1"),
                ("VLAN0010", "Gi0/2"),
                ("VLAN0020", "Gi0/1"),
                ("VLAN0020", "Gi0/2"),
            ],
            false,
        );
        let f = found(&two, &[], LOOP);
        assert_eq!(f.len(), 1, "one ring, whatever VLANs it is open in: {f:#?}");
        assert!(f[0].says.contains("in VLANs 10 and 20,"), "{}", f[0].says);
        assert!(found(&pair(&[("VLAN0010", "Port-channel1")], true), &[], LOOP).is_empty());
        let itself: BTreeMap<String, DeviceTables> = [(
            "A".to_string(),
            bridge(
                &[
                    ("VLAN0010", "Gi0/3", d.0, d.1),
                    ("VLAN0010", "Gi0/4", d.0, d.1),
                ],
                &[("Gi0/3", "A", "Gi0/4"), ("Gi0/4", "A", "Gi0/3")],
            ),
        )]
        .into();
        assert_eq!(found(&itself, &[], LOOP).len(), 1);
    }

    #[test]
    fn crc_errors_at_both_ends_of_a_link_are_the_cable() {
        let link = [TopoLink {
            a: "SW1".into(),
            a_port: "Gi1/0/2".into(),
            b: "SW2".into(),
            b_port: "ge-0/0/47".into(),
        }];
        let now = |a: &str, b: &str| -> BTreeMap<String, DeviceTables> {
            [
                (
                    "SW1".to_string(),
                    tables(&[(
                        "counters",
                        vec![row(&[("port", "GigabitEthernet1/0/2"), ("crc", a)])],
                    )]),
                ),
                (
                    "SW2".to_string(),
                    tables(&[("counters", vec![row(&[("port", "ge-0/0/47"), ("crc", b)])])]),
                ),
            ]
            .into()
        };
        let both = found(&now("120", "4310"), &link, "x.link_errors_both_ends");
        assert_eq!(both.len(), 1, "{both:?}");
        assert_eq!(
            (
                both[0].device.as_str(),
                both[0].fields["peer"].as_str(),
                both[0].fields["crc"].as_str()
            ),
            ("SW2", "SW1", "4310")
        );
        assert!(
            found(&now("0", "4310"), &link, "x.link_errors_both_ends").is_empty(),
            "one end only is that port, not the cable"
        );
    }

    #[test]
    fn a_site_to_site_peer_without_an_ike_sa_is_down() {
        let fw = |sas: Vec<BTreeMap<String, String>>| -> BTreeMap<String, DeviceTables> {
            [(
                "FW1".to_string(),
                tables(&[
                    (
                        "vpn_peers",
                        vec![
                            row(&[("peer", "192.0.2.20")]),
                            row(&[("peer", "DefaultL2LGroup")]),
                        ],
                    ),
                    ("vpn_sas", sas),
                ]),
            )]
            .into()
        };
        assert!(found(
            &fw(vec![row(&[("remote", "192.0.2.20"), ("state", "READY")])]),
            &[],
            "x.vpn_peer_no_sa"
        )
        .is_empty());
        let down = found(&fw(Vec::new()), &[], "x.vpn_peer_no_sa");
        assert_eq!(
            down.len(),
            1,
            "only the peer named by its address: {down:?}"
        );
        assert_eq!(down[0].fields["peer"], "192.0.2.20");
        let stuck = found(
            &fw(vec![row(&[
                ("remote", "192.0.2.20"),
                ("state", "MM_WAIT_MSG2"),
            ])]),
            &[],
            "x.vpn_peer_no_sa",
        );
        assert!(stuck[0].says.contains("MM_WAIT_MSG2"), "{stuck:?}");
        // Without the security associations answered, nothing is judged.
        let unasked: BTreeMap<String, DeviceTables> = [(
            "FW1".to_string(),
            tables(&[("vpn_peers", vec![row(&[("peer", "192.0.2.20")])])]),
        )]
        .into();
        assert!(found(&unasked, &[], "x.vpn_peer_no_sa").is_empty());
    }

    #[test]
    fn an_access_point_a_switch_sees_but_the_controller_lacks_is_not_joined() {
        let now = |state: Option<&str>| -> BTreeMap<String, DeviceTables> {
            let mut aps = vec![row(&[("name", "AP-1"), ("state", "Registered")])];
            if let Some(s) = state {
                aps.push(row(&[("name", "AP-2"), ("state", s)]));
            }
            [
                ("WLC1".to_string(), tables(&[("aps", aps)])),
                (
                    "SW1".to_string(),
                    tables(&[(
                        "neighbors",
                        vec![
                            row(&[
                                ("remote", "AP-1"),
                                ("local_port", "Gi1/0/1"),
                                ("platform", "cisco C9120AXI-B"),
                            ]),
                            row(&[
                                ("remote", "AP-2.example.test"),
                                ("local_port", "Gi1/0/2"),
                                ("platform", "cisco C9120AXI-E"),
                            ]),
                            row(&[
                                ("remote", "SW2"),
                                ("local_port", "Gi1/0/48"),
                                ("platform", "cisco C9300-48P"),
                            ]),
                        ],
                    )]),
                ),
            ]
            .into()
        };
        let missing = found(&now(None), &[], "x.ap_not_joined");
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert_eq!(
            (
                missing[0].device.as_str(),
                missing[0].fields["ap"].as_str(),
                missing[0].fields["switch"].as_str()
            ),
            ("WLC1", "AP-2", "SW1")
        );
        assert!(found(&now(Some("Registered")), &[], "x.ap_not_joined").is_empty());
        assert!(found(&now(Some("Downloading")), &[], "x.ap_not_joined")[0]
            .says
            .contains("Downloading"));
    }

    #[test]
    fn an_interface_with_an_address_and_no_link_is_down() {
        // PAN-OS: the state on the hardware row, the address on the logical one.
        let pa: BTreeMap<String, DeviceTables> = [(
            "FW1".to_string(),
            tables(&[(
                "interfaces",
                vec![
                    row(&[("port", "ethernet1/1"), ("status", "up")]),
                    row(&[("port", "ethernet1/3"), ("status", "down(autoneg)")]),
                    row(&[("port", "ethernet1/4"), ("status", "down(autoneg)")]),
                    row(&[
                        ("port", "ethernet1/1"),
                        ("zone", "untrust"),
                        ("ip", "203.0.113.10/29"),
                    ]),
                    row(&[
                        ("port", "ethernet1/3"),
                        ("zone", "dmz"),
                        ("ip", "172.20.60.1/24"),
                    ]),
                ],
            )]),
        )]
        .into();
        let down = found(&pa, &[], "x.addressed_port_down");
        assert_eq!(
            down.len(),
            1,
            "a port without an address is not judged: {down:?}"
        );
        assert_eq!(
            (
                down[0].fields["port"].as_str(),
                down[0].fields["zone"].as_str()
            ),
            ("ethernet1/3", "dmz")
        );
        // An ASA's brief: one row each; a shut port is not a fault.
        let asa: BTreeMap<String, DeviceTables> = [(
            "FW1".to_string(),
            tables(&[(
                "interfaces",
                vec![
                    row(&[
                        ("port", "GigabitEthernet1/3"),
                        ("status", "admin-down"),
                        ("ip", "172.20.50.1"),
                    ]),
                    row(&[
                        ("port", "GigabitEthernet1/4"),
                        ("status", "down"),
                        ("ip", "unassigned"),
                    ]),
                ],
            )]),
        )]
        .into();
        assert!(found(&asa, &[], "x.addressed_port_down").is_empty());
    }

    /// Two switches joined by a port-channel of two cables. `sw1` and
    /// `po13` are what SW1's members and its bundle allow; SW2 allows
    /// VLANs 10, 20 and 30 throughout. `told`: whether the switches say
    /// which ports their bundles are made of.
    fn bundled(sw1: [&str; 2], po13: &str, told: bool) -> BTreeMap<String, DeviceTables> {
        let trunk = |port: &str, allowed: &str, bundle: &str| {
            let mode = if bundle.is_empty() {
                "trunk".to_string()
            } else {
                format!("trunk (member of bundle {bundle})")
            };
            row(&[
                ("port", port),
                ("mode", &mode),
                ("native", "1"),
                ("allowed", allowed),
            ])
        };
        let vlans = vec![
            row(&[("vlan", "10"), ("status", "active")]),
            row(&[("vlan", "20"), ("status", "active")]),
            row(&[("vlan", "30"), ("status", "active")]),
        ];
        let mtu = |port: &str, mtu: &str| row(&[("port", port), ("mtu", mtu)]);
        let mut a = vec![
            (
                "switchport",
                vec![
                    trunk("Twe1/0/5", sw1[0], "Po13"),
                    trunk("Twe1/0/6", sw1[1], "Po13"),
                    trunk("Po13", po13, ""),
                ],
            ),
            ("vlans", vlans.clone()),
            (
                "counters",
                vec![
                    mtu("TwentyFiveGigE1/0/5", "9198"),
                    mtu("TwentyFiveGigE1/0/6", "9198"),
                    mtu("Port-channel13", "9198"),
                ],
            ),
        ];
        let mut b = vec![
            (
                "switchport",
                vec![
                    trunk("Te1/1/1", "10,20,30", "Po1"),
                    trunk("Te1/1/2", "10,20,30", "Po1"),
                    trunk("Po1", "10,20,30", ""),
                ],
            ),
            ("vlans", vlans),
            (
                "counters",
                vec![
                    mtu("TenGigabitEthernet1/1/1", "1500"),
                    mtu("TenGigabitEthernet1/1/2", "1500"),
                    mtu("Port-channel1", "1500"),
                ],
            ),
        ];
        if told {
            // As IOS says it, a row a member; and as NX-OS does, a row a bundle.
            a.push((
                "bundles",
                vec![
                    row(&[("bundle", "Po13"), ("members", "Twe1/0/5")]),
                    row(&[("bundle", "Po13"), ("members", "Twe1/0/6")]),
                ],
            ));
            b.push((
                "bundles",
                vec![row(&[("bundle", "Po1"), ("members", "Te1/1/1,Te1/1/2")])],
            ));
        }
        [
            ("SW1".to_string(), tables(&a)),
            ("SW2".to_string(), tables(&b)),
        ]
        .into()
    }

    /// The bundle as a discovery draws it, and its two cables as the
    /// neighbour tables show them.
    fn bundle_links() -> Vec<TopoLink> {
        [
            ("Po13", "Po1"),
            ("TwentyFiveGigE1/0/5", "TenGigabitEthernet1/1/1"),
            ("TwentyFiveGigE1/0/6", "TenGigabitEthernet1/1/2"),
        ]
        .into_iter()
        .map(|(a, b)| TopoLink {
            a: "SW1".into(),
            a_port: a.into(),
            b: "SW2".into(),
            b_port: b.into(),
        })
        .collect()
    }

    // A VLAN taken off a port-channel was reported three times, for the
    // bundle and for each member that only follows it.
    #[test]
    fn a_vlan_missing_on_a_port_channel_is_found_once_on_the_bundle() {
        let links = bundle_links();
        let now = bundled(["10,20", "10,20"], "10,20", true);
        // Drawn as a bundle, seen as its cables, or both: the same finding.
        for links in [&links[..], &links[..1], &links[1..]] {
            let found = found(&now, links, "x.trunk_vlan_mismatch");
            assert_eq!(found.len(), 1, "{links:?}: {found:#?}");
            let f = &found[0];
            assert_eq!(
                (
                    f.device.as_str(),
                    f.fields["port"].as_str(),
                    f.fields["vlan"].as_str(),
                    f.fields["peer"].as_str(),
                    f.fields["peer_port"].as_str(),
                ),
                ("SW1", "Po13", "30", "SW2", "Po1")
            );
            assert_eq!(f.fields["bundle_members"], "Twe1/0/5, Twe1/0/6");
            assert!(
                f.evidence.iter().any(|e| e
                    == "Member ports of SW1 Po13, which take the VLANs it carries from it: Twe1/0/5, Twe1/0/6"),
                "{:?}",
                f.evidence
            );
        }
    }

    #[test]
    fn a_member_set_apart_from_its_bundle_is_found_on_itself() {
        // The bundle carries VLAN 30; one member's own list has lost it.
        let now = bundled(["10,20", "10,20,30"], "10,20,30", true);
        let found = found(&now, &bundle_links(), "x.trunk_vlan_mismatch");
        assert_eq!(found.len(), 1, "{found:#?}");
        let f = &found[0];
        assert_eq!(
            (f.fields["port"].as_str(), f.fields["peer_port"].as_str()),
            ("TwentyFiveGigE1/0/5", "Po1")
        );
        assert!(
            !f.fields.contains_key("bundle_members"),
            "a port of its own has no members: {:?}",
            f.fields
        );
    }

    #[test]
    fn cables_no_switch_calls_a_bundle_are_compared_each() {
        let now = bundled(["10,20", "10,20"], "10,20", false);
        let found = found(&now, &bundle_links()[1..], "x.trunk_vlan_mismatch");
        let ports: Vec<&str> = found.iter().map(|f| f.fields["port"].as_str()).collect();
        assert_eq!(ports, ["TwentyFiveGigE1/0/5", "TwentyFiveGigE1/0/6"]);
        assert!(found
            .iter()
            .all(|f| !f.fields.contains_key("bundle_members")));
    }

    #[test]
    fn an_mtu_set_on_a_port_channel_differs_once() {
        let now = bundled(["10,20,30", "10,20,30"], "10,20,30", true);
        let all = found(&now, &bundle_links(), "x.mtu_mismatch");
        assert_eq!(all.len(), 1, "{all:#?}");
        // Seen as its cables alone, it is still the bundle's.
        let found = found(&now, &bundle_links()[1..], "x.mtu_mismatch");
        assert_eq!(found.len(), 1, "{found:#?}");
        let f = &found[0];
        assert_eq!(
            (
                f.device.as_str(),
                f.fields["port"].as_str(),
                f.fields["peer_port"].as_str(),
                f.fields["bundle_members"].as_str(),
            ),
            (
                "SW1",
                "Port-channel13",
                "Port-channel1",
                "TwentyFiveGigE1/0/5, TwentyFiveGigE1/0/6"
            )
        );
    }

    /// [`bundled`] with SW2 naming no bundle of its own (its platform has
    /// no command for it at this depth), allowing `sw2` on its two cabled
    /// ports and on Po1, each with MTU `mtu`.
    fn one_end_silent(sw2: [&str; 3], mtu: &str) -> BTreeMap<String, DeviceTables> {
        let mut now = bundled(["10,20,30", "10,20,30"], "10,20,30", true);
        let b = now.get_mut("SW2").unwrap();
        b.remove("bundles");
        for (r, allowed) in b.get_mut("switchport").unwrap().iter_mut().zip(sw2) {
            r.insert("mode".into(), "trunk".into());
            r.insert("allowed".into(), allowed.into());
        }
        for r in b.get_mut("counters").unwrap() {
            r.insert("mtu".into(), mtu.into());
        }
        now
    }

    // Only the end that says which ports its bundle is made of was read as
    // a bundle. The other end's cables were then three trunks, and a VLAN
    // taken off its port-channel three findings, two of them on member
    // ports with a line written for each.
    #[test]
    fn a_vlan_missing_on_the_end_that_names_no_bundle_is_found_once() {
        let links = bundle_links();
        let now = one_end_silent(["10,20", "10,20", "10,20"], "1500");
        // Drawn bundle to bundle beside its cables: the far end is the port
        // the drawing names, and the cabled ports set like it are its.
        let all = found(&now, &links, "x.trunk_vlan_mismatch");
        assert_eq!(all.len(), 1, "{all:#?}");
        let f = &all[0];
        assert_eq!(
            (
                f.device.as_str(),
                f.fields["port"].as_str(),
                f.fields["peer"].as_str(),
                f.fields["peer_port"].as_str(),
            ),
            ("SW2", "Po1", "SW1", "Po13")
        );
        assert!(!f.fields.contains_key("bundle_unseen"), "{:?}", f.fields);
        assert!(
            f.evidence
                .iter()
                .any(|e| e.contains("TenGigabitEthernet1/1/1")
                    && e.contains("TenGigabitEthernet1/1/2")
                    && e.contains("cabled to member ports of SW1 Po13")),
            "{:?}",
            f.evidence
        );
        // Seen as its cables alone: still one finding, on the first cabled
        // port, which says that its own bundle was not read.
        let cables = found(&now, &links[1..], "x.trunk_vlan_mismatch");
        assert_eq!(cables.len(), 1, "{cables:#?}");
        let f = &cables[0];
        assert_eq!(
            (
                f.device.as_str(),
                f.fields["port"].as_str(),
                f.fields["peer_port"].as_str(),
                f.fields["bundle_unseen"].as_str(),
            ),
            ("SW2", "TenGigabitEthernet1/1/1", "Po13", "SW1 Po13")
        );
        assert!(
            f.evidence
                .iter()
                .any(|e| e.contains("TenGigabitEthernet1/1/2")
                    && e.contains("cabled to member ports of SW1 Po13")),
            "{:?}",
            f.evidence
        );
        // The same from the other side of each link.
        let turned: Vec<TopoLink> = links
            .iter()
            .map(|l| TopoLink {
                a: l.b.clone(),
                a_port: l.b_port.clone(),
                b: l.a.clone(),
                b_port: l.a_port.clone(),
            })
            .collect();
        assert_eq!(found(&now, &turned, "x.trunk_vlan_mismatch").len(), 1);
        assert_eq!(found(&now, &turned[1..], "x.trunk_vlan_mismatch").len(), 1);
    }

    #[test]
    fn a_cabled_port_set_differently_from_the_others_is_compared_on_its_own() {
        // Po1 and one cable have lost VLAN 30 and VLAN 20; the other cable
        // has lost VLAN 30 only: it is not set as Po1 is.
        let now = one_end_silent(["10", "10,20", "10"], "1500");
        let all = found(&now, &bundle_links(), "x.trunk_vlan_mismatch");
        let on: Vec<(&str, &str)> = all
            .iter()
            .map(|f| (f.fields["port"].as_str(), f.fields["vlan"].as_str()))
            .collect();
        assert_eq!(
            on,
            [
                ("Po1", "20"),
                ("Po1", "30"),
                ("TenGigabitEthernet1/1/2", "30")
            ],
            "{all:#?}"
        );
        // The one apart is still cabled into a bundle its switch did not name.
        assert_eq!(all[2].fields["bundle_unseen"], "SW1 Po13");
    }

    #[test]
    fn an_mtu_set_on_the_end_that_names_no_bundle_differs_once() {
        let mut now = one_end_silent(["10,20,30", "10,20,30", "10,20,30"], "9198");
        for r in now
            .get_mut("SW1")
            .unwrap()
            .get_mut("counters")
            .unwrap()
            .iter_mut()
        {
            r.insert("mtu".into(), "1500".into());
        }
        for links in [&bundle_links()[..], &bundle_links()[1..]] {
            let all = found(&now, links, "x.mtu_mismatch");
            assert_eq!(all.len(), 1, "{all:#?}");
            // Named as the link names it, or as the bundle's own row does.
            assert_eq!(
                (
                    all[0].device.as_str(),
                    canon_port(&all[0].fields["peer_port"])
                ),
                ("SW2", "po13".to_string())
            );
        }
        let cables = found(&now, &bundle_links()[1..], "x.mtu_mismatch");
        assert_eq!(cables[0].fields["bundle_unseen"], "SW1 Port-channel13");
    }

    #[test]
    fn a_native_vlan_that_differs_across_a_bundle_one_end_names_is_found_once() {
        let mut now = one_end_silent(["10,20,30", "10,20,30", "10,20,30"], "1500");
        for r in now
            .get_mut("SW2")
            .unwrap()
            .get_mut("switchport")
            .unwrap()
            .iter_mut()
        {
            r.insert("native".into(), "99".into());
        }
        let links = bundle_links();
        let turned: Vec<TopoLink> = links
            .iter()
            .map(|l| TopoLink {
                a: l.b.clone(),
                a_port: l.b_port.clone(),
                b: l.a.clone(),
                b_port: l.a_port.clone(),
            })
            .collect();
        for links in [&links[..], &links[1..], &turned[..], &turned[1..]] {
            let all = found(&now, links, "x.native_vlan_mismatch");
            assert_eq!(all.len(), 1, "{links:?}: {all:#?}");
        }
    }

    // A port the switch lists as a member of the bundle, suspended and so
    // read as no trunk, was left out of the members a fix on the bundle
    // says it reaches, though the switch applies the bundle's lines to it.
    #[test]
    fn a_member_the_switch_lists_but_set_differently_is_still_named_as_a_member() {
        let mut now = bundled(["10,20", "10,20"], "10,20", true);
        let a = now.get_mut("SW1").unwrap();
        a.get_mut("switchport").unwrap().push(row(&[
            ("port", "Twe1/0/7"),
            ("mode", "down (suspended member of bundle Po13)"),
            ("native", "1"),
            ("allowed", "10,20"),
        ]));
        a.get_mut("bundles")
            .unwrap()
            .push(row(&[("bundle", "Po13"), ("members", "Twe1/0/7")]));
        let found = found(&now, &bundle_links(), "x.trunk_vlan_mismatch");
        assert_eq!(found.len(), 1, "{found:#?}");
        let f = &found[0];
        assert_eq!(f.fields["bundle_members"], "Twe1/0/5, Twe1/0/6, Twe1/0/7");
        assert!(
            f.evidence.iter().any(|e| e
                == "Member ports of SW1 Po13, which take the VLANs it carries from it: Twe1/0/5, Twe1/0/6, Twe1/0/7"),
            "{:?}",
            f.evidence
        );
        assert!(
            f.evidence
                .iter()
                .any(|e| e
                    == "Of those, set differently from Po13 where this run read them: Twe1/0/7"),
            "{:?}",
            f.evidence
        );
    }

    // Every member differing from the bundle left the finding with no word
    // of members at all.
    #[test]
    fn members_that_all_differ_from_their_bundle_are_still_its_members() {
        // The bundle has lost VLAN 30; its members' own rows still list it.
        let now = bundled(["10,20,30", "10,20,30"], "10,20", true);
        let found = found(&now, &bundle_links()[..1], "x.trunk_vlan_mismatch");
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].fields["port"], "Po13");
        assert_eq!(found[0].fields["bundle_members"], "Twe1/0/5, Twe1/0/6");
    }

    fn source(command: &str, asked_ms: i64, rows: std::ops::Range<usize>) -> crate::model::Source {
        crate::model::Source {
            command: command.into(),
            asked_ms,
            rows,
        }
    }

    fn sourced(t: &[(&str, Vec<crate::model::Source>)]) -> Sources {
        t.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    /// (device, table, command, time, run) of each cite.
    fn cited(f: &Finding) -> Vec<(&str, &str, &str, i64, &str)> {
        f.cites
            .iter()
            .map(|c| {
                (
                    c.device.as_str(),
                    c.table.as_str(),
                    c.command.as_str(),
                    c.at_ms,
                    c.run.as_str(),
                )
            })
            .collect()
    }

    /// A finding read across devices cites each device's answer: the
    /// command that filled the very row it compared, and every command that
    /// filled a table it read whole, each with when it was answered; the
    /// device it is on first.
    #[test]
    fn a_comparison_across_devices_cites_each_device_s_command_and_time() {
        let link = [TopoLink {
            a: "SW1".into(),
            a_port: "Gi1/0/2".into(),
            b: "SW2".into(),
            b_port: "Gi1/0/1".into(),
        }];
        let vlans = || {
            vec![
                row(&[("vlan", "10"), ("status", "active")]),
                row(&[("vlan", "30"), ("status", "active")]),
            ]
        };
        let now: BTreeMap<String, DeviceTables> = [
            (
                "SW1".to_string(),
                tables(&[
                    (
                        "switchport",
                        vec![
                            row(&[("port", "Gi1/0/1"), ("mode", "access")]),
                            row(&[
                                ("port", "GigabitEthernet1/0/2"),
                                ("mode", "trunk"),
                                ("allowed", "10"),
                            ]),
                        ],
                    ),
                    ("vlans", vlans()),
                ]),
            ),
            (
                "SW2".to_string(),
                tables(&[
                    (
                        "switchport",
                        vec![row(&[
                            ("port", "Gi1/0/1"),
                            ("mode", "trunk"),
                            ("allowed", "10,30"),
                        ])],
                    ),
                    ("vlans", vlans()),
                ]),
            ),
        ]
        .into();
        let sources: BTreeMap<String, Sources> = [
            (
                "SW1".to_string(),
                sourced(&[
                    (
                        "switchport",
                        vec![
                            source("show interfaces Gi1/0/1 switchport", 1_000, 0..1),
                            source("show interfaces Gi1/0/2 switchport", 2_000, 1..2),
                        ],
                    ),
                    ("vlans", vec![source("show vlan brief", 3_000, 0..2)]),
                ]),
            ),
            (
                "SW2".to_string(),
                sourced(&[
                    (
                        "switchport",
                        vec![source("show interfaces switchport", 4_000, 0..1)],
                    ),
                    ("vlans", vec![source("show vlan brief", 5_000, 0..2)]),
                ]),
            ),
        ]
        .into();
        let lib = crate::Library::embedded();
        let roles = BTreeMap::new();
        let input = Input {
            now: &now,
            before: None,
            links: &link,
            roles: &roles,
            sources: &sources,
            before_sources: None,
        };
        let (found, _) = run(&lib.analyses, &input);
        let f = found
            .iter()
            .find(|f| f.check == "x.trunk_vlan_mismatch")
            .unwrap_or_else(|| panic!("{found:?}"));
        assert_eq!(
            (f.device.as_str(), f.fields["peer"].as_str()),
            ("SW1", "SW2")
        );
        assert_eq!(
            cited(f),
            [
                (
                    "SW1",
                    "switchport",
                    "show interfaces Gi1/0/2 switchport",
                    2_000,
                    ""
                ),
                ("SW1", "vlans", "show vlan brief", 3_000, ""),
                ("SW2", "switchport", "show interfaces switchport", 4_000, ""),
                ("SW2", "vlans", "show vlan brief", 5_000, ""),
            ]
        );
        // Read from more than one answer, it names no single command.
        assert!(f.command.is_empty() && f.asked_ms == 0);
        // Without the answers, nothing is cited and nothing else changes.
        let bare = BTreeMap::new();
        let (plain, _) = run(
            &lib.analyses,
            &Input {
                sources: &bare,
                ..input
            },
        );
        let p = plain
            .iter()
            .find(|p| p.check == "x.trunk_vlan_mismatch")
            .unwrap();
        assert!(p.cites.is_empty());
        assert_eq!(
            (p.id.as_str(), p.says.as_str()),
            (f.id.as_str(), f.says.as_str())
        );
    }

    /// A comparison read from one answer names it as a finding read on one
    /// device does.
    #[test]
    fn a_comparison_on_one_answer_names_its_command() {
        let now: BTreeMap<String, DeviceTables> = [(
            "FW1".to_string(),
            tables(&[(
                "acl_entries",
                vec![
                    row(&[
                        ("acl", "OUTSIDE"),
                        ("line", "1"),
                        ("action", "deny"),
                        ("match", "tcp host 192.0.2.5 host 198.51.100.7 eq 443"),
                        ("hits", "12"),
                    ]),
                    row(&[
                        ("acl", "OUTSIDE"),
                        ("line", "2"),
                        ("action", "permit"),
                        ("match", "tcp host 192.0.2.5 host 198.51.100.7 eq 443"),
                        ("hits", "0"),
                    ]),
                ],
            )]),
        )]
        .into();
        let sources: BTreeMap<String, Sources> = [(
            "FW1".to_string(),
            sourced(&[("acl_entries", vec![source("show access-list", 7_000, 0..2)])]),
        )]
        .into();
        let lib = crate::Library::embedded();
        let roles = BTreeMap::new();
        let (found, _) = run(
            &lib.analyses,
            &Input {
                now: &now,
                before: None,
                links: &[],
                roles: &roles,
                sources: &sources,
                before_sources: None,
            },
        );
        let f = found
            .iter()
            .find(|f| f.check == "x.acl_deny_before_permit")
            .unwrap_or_else(|| panic!("{found:?}"));
        assert_eq!(
            cited(f),
            [("FW1", "acl_entries", "show access-list", 7_000, "")]
        );
        assert_eq!(
            (f.command.as_str(), f.asked_ms),
            ("show access-list", 7_000)
        );
    }

    /// What a comparison with the previous run read there is cited as that
    /// run's answer, beside this run's.
    #[test]
    fn a_comparison_with_the_previous_run_cites_both_runs() {
        let before: BTreeMap<String, DeviceTables> = [(
            "R1".to_string(),
            tables(&[(
                "ospf",
                vec![row(&[
                    ("neighbor", "192.0.2.2"),
                    ("state", "FULL/DR"),
                    ("interface", "Gi0/1"),
                ])],
            )]),
        )]
        .into();
        let now: BTreeMap<String, DeviceTables> =
            [("R1".to_string(), tables(&[("ospf", Vec::new())]))].into();
        let earlier: BTreeMap<String, Sources> = [(
            "R1".to_string(),
            sourced(&[("ospf", vec![source("show ip ospf neighbor", 1_000, 0..1)])]),
        )]
        .into();
        let sources: BTreeMap<String, Sources> = [(
            "R1".to_string(),
            sourced(&[("ospf", vec![source("show ip ospf neighbor", 9_000, 0..0)])]),
        )]
        .into();
        let lib = crate::Library::embedded();
        let roles = BTreeMap::new();
        let (found, _) = run(
            &lib.analyses,
            &Input {
                now: &now,
                before: Some(&before),
                links: &[],
                roles: &roles,
                sources: &sources,
                before_sources: Some(("d-previous", &earlier)),
            },
        );
        let f = found
            .iter()
            .find(|f| f.check == "x.ospf_neighbor_lost")
            .unwrap_or_else(|| panic!("{found:?}"));
        assert_eq!(
            cited(f),
            [
                ("R1", "ospf", "show ip ospf neighbor", 1_000, "d-previous"),
                ("R1", "ospf", "show ip ospf neighbor", 9_000, "")
            ]
        );
        assert!(
            f.command.is_empty(),
            "two answers, one of them the previous run's"
        );
    }

    #[test]
    fn vlan_lists() {
        assert_eq!(vlan_set("1-3,10"), [1, 2, 3, 10].into());
        assert_eq!(vlan_set("ALL").len(), 4094);
        assert!(vlan_set("none").is_empty());
        assert_eq!(vlan_set("10,20 30"), [10, 20, 30].into());
    }
}

#[cfg(test)]
mod startup_header_tests {
    use super::config_diff;

    #[test]
    fn the_startup_configuration_s_size_line_is_not_configuration() {
        // IOS prints how much of NVRAM the saved configuration uses above it;
        // the running configuration has no such line. Invented values.
        let running = "Building configuration...\n\nCurrent configuration : 5738 bytes\n!\nhostname SW-1\n!\nend\n";
        let startup = "Using 5738 out of 2097152 bytes, uncompressed size = 12001 bytes\n!\nhostname SW-1\n!\nend\n";
        assert!(
            config_diff(startup, running, &[]).is_empty(),
            "{:?}",
            config_diff(startup, running, &[])
        );
        let plain = "Using 5738 out of 2097152 bytes\n!\nhostname SW-1\nend\n";
        assert!(config_diff(plain, running, &[]).is_empty());
    }
}
