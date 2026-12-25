//! Where a ring of switches could close without the run seeing it, and
//! what a ring that is open reaches.
//!
//! That no ring is open is said only where every way round was read. What
//! was not: a cable to a switch the run did not read, a VLAN a switch
//! carries and keeps no spanning tree for, a trunk nobody is heard on. Two
//! such ports on switches joined anyway may be the two ends of one ring.

use std::collections::{BTreeMap, BTreeSet};

use crate::analyses::{
    bundle_of, cable_end, canon_port, get, is_trunk, named_among, port_row, rings, rows, segments,
    vlan_set, vlans_on, DeviceTables, Joint,
};
use crate::correlate::Port;
use crate::model::NotChecked;
use crate::neighbour::{kind, Kind};

type Now = BTreeMap<String, DeviceTables>;
type Row = BTreeMap<String, String>;

/// Said of a switch, and not of each of its ports.
const HEARS_NOBODY: &str =
    "it hears no neighbour on any port, so where its ports lead is not known";

/// The port as spanning tree has it: the bundle a member is of.
fn in_tree(t: &DeviceTables, device: &str, port: &str) -> Port {
    (
        device.to_string(),
        canon_port(bundle_of(t, port).unwrap_or(port)),
    )
}

/// The device answered with its ports' states.
fn told(t: &DeviceTables) -> bool {
    !rows(t, "stp_ports").is_empty()
}

/// It has VLANs of its own, or a spanning tree.
fn bridges(t: &DeviceTables) -> bool {
    !rows(t, "vlans").is_empty() || !rows(t, "stp_root").is_empty()
}

/// The VLAN of a per-VLAN tree; none for an MST instance.
fn vlan_of_tree(tree: &str) -> Option<u16> {
    tree.to_ascii_uppercase()
        .strip_prefix("VLAN")
        .and_then(|n| n.parse().ok())
}

/// Whether the port carries the VLAN, by its switchport row; one with no
/// row may.
fn carries(t: &DeviceTables, port: &str, vlan: u16) -> bool {
    let Some(r) = port_row(t, "switchport", "port", port) else {
        return true;
    };
    if is_trunk(r) {
        vlan_set(get(r, "allowed")).contains(&vlan)
    } else {
        get(r, "access_vlan").trim().parse() == Ok(vlan)
    }
}

/// One switch as the check reads it.
struct Switch<'t> {
    tables: &'t DeviceTables,
    /// Port → the neighbours heard on it.
    heard: BTreeMap<String, Vec<&'t Row>>,
    /// The VLANs it carries and has no tree for, where its trees are per
    /// VLAN.
    dark: BTreeSet<u16>,
}

fn switches(now: &Now) -> BTreeMap<&str, Switch<'_>> {
    now.iter()
        .filter(|(_, t)| told(t))
        .map(|(d, t)| {
            let mut heard: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
            for n in rows(t, "neighbors") {
                heard
                    .entry(in_tree(t, d, get(n, "local_port")).1)
                    .or_default()
                    .push(n);
            }
            let trees: Vec<Option<u16>> = rows(t, "stp_ports")
                .iter()
                .map(|r| vlan_of_tree(get(r, "tree")))
                .collect();
            let dark = if trees.iter().any(Option::is_none) {
                BTreeSet::new()
            } else {
                vlans_on(t)
                    .into_iter()
                    // The four every Catalyst lists for media it has not.
                    .filter(|v| !(1002..=1005).contains(v) && !trees.contains(&Some(*v)))
                    .collect()
            };
            (
                d.as_str(),
                Switch {
                    tables: t,
                    heard,
                    dark,
                },
            )
        })
        .collect()
}

/// Why the far side of a forwarding port is not known to the run, if it is
/// not. `fars`: the ports at the other end of its cable.
fn unseen(
    now: &Now,
    all: &BTreeMap<&str, Switch<'_>>,
    tree: &str,
    port: &Port,
    row: Option<&Row>,
    fars: &[&Port],
) -> Option<String> {
    let me = &all[port.0.as_str()];
    for (far, far_port) in fars {
        let Some(them) = all.get(far.as_str()) else {
            // A switch that did not say is named once, for all its cables.
            continue;
        };
        let states = rows(them.tables, "stp_ports");
        let has_tree = states.iter().any(|r| get(r, "tree") == tree);
        let names_port = |table: &str| port_row(them.tables, table, "port", far_port).is_some();
        if has_tree && !names_port("stp_ports") && !names_port("interfaces") {
            return Some(format!(
                "leads to {far}, which has no port of the name it gave"
            ));
        }
        let vlan = vlan_of_tree(tree);
        let same_kind = states
            .iter()
            .all(|r| vlan_of_tree(get(r, "tree")).is_some() == vlan.is_some());
        if !has_tree && !same_kind {
            return Some(format!(
                "leads to {far}, which runs another kind of spanning tree"
            ));
        }
    }
    let mode = port_row(me.tables, "switchport", "port", &port.1);
    let trunk = mode.is_some_and(is_trunk);
    // One a person set for a host (PortFast) is taken at that word.
    let edge = row.is_some_and(|r| !get(r, "edge").is_empty());
    let heard = me.heard.get(&port.1).map(Vec::as_slice).unwrap_or_default();
    for n in heard {
        let name = get(n, "remote").trim();
        match named_among(now, name) {
            Some(d) if !fars.iter().any(|(far, _)| *far == d) && bridges(&now[&d]) => {
                return Some(format!("leads to {d}, which does not say on which port"));
            }
            Some(_) => {}
            None if matches!(kind(n), Kind::Other | Kind::Router) => {}
            // A switch says it bridges; what says nothing, on a port for a
            // host, is one.
            None if kind(n) == Kind::Unsaid && (edge || (mode.is_some() && !trunk)) => {}
            None => {
                return Some(match (name, kind(n)) {
                    ("", _) => "leads to a neighbour that gives no name and was not read".into(),
                    (_, Kind::Switch) => {
                        format!("leads to {name}, a switch that was not read")
                    }
                    _ => format!("leads to {name}, which was not read and may be a switch"),
                });
            }
        }
    }
    if !fars.is_empty() || !heard.is_empty() {
        return None;
    }
    if me.heard.is_empty() {
        return Some(HEARS_NOBODY.into());
    }
    (trunk && !edge).then(|| "is a trunk on which no neighbour is heard".into())
}

/// Why the run cannot say that no ring is open: for each switch, what of
/// its ports leaves room for one. Empty where every way round was read.
pub(crate) fn gaps(check: &str, now: &Now, cables: &[Joint<'_>]) -> Vec<NotChecked> {
    let all = switches(now);
    let mut why: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut said: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut say = |device: &'_ str, line: String| {
        if let Some((d, _)) = now.get_key_value(device) {
            if why.entry(d).or_default().insert(line.clone()) {
                said.entry(d).or_default().push(line);
            }
        }
    };
    for (d, t) in now {
        if bridges(t) && !told(t) {
            say(
                d,
                "what each of its ports does in the spanning tree was not read".into(),
            );
        }
    }
    let mut trees: BTreeSet<String> = all
        .values()
        .flat_map(|s| rows(s.tables, "stp_ports"))
        .map(|r| get(r, "tree").to_string())
        .collect();
    trees.extend(
        all.values()
            .flat_map(|s| &s.dark)
            .map(|v| format!("VLAN{v:04}")),
    );
    // Port → the ports at the other end of its cable.
    let mut far: BTreeMap<&Port, Vec<&Port>> = BTreeMap::new();
    for (a, b, ..) in cables {
        far.entry(a).or_default().push(b);
        far.entry(b).or_default().push(a);
    }
    let of = |p: &Port| far.get(p).map(Vec::as_slice).unwrap_or_default();
    // Ring after ring of the same ports, tree after tree, is one gap.
    let mut done: BTreeSet<(Port, String)> = BTreeSet::new();
    for tree in &trees {
        // Every port that forwards in it, or may: with why it only may.
        let mut open: BTreeMap<Port, (Option<&Row>, Option<String>)> = BTreeMap::new();
        for (d, s) in &all {
            for r in rows(s.tables, "stp_ports") {
                if get(r, "tree") == tree && get(r, "state").eq_ignore_ascii_case("forwarding") {
                    let p = (d.to_string(), canon_port(get(r, "port")));
                    open.insert(p, (Some(r), None));
                }
            }
            let Some(vlan) = vlan_of_tree(tree).filter(|v| s.dark.contains(v)) else {
                continue;
            };
            let cabled = cables.iter().flat_map(|(a, b, ..)| [a, b]);
            let ports: BTreeSet<&str> = cabled
                .filter(|p| p.0 == *d)
                .map(|p| p.1.as_str())
                .chain(s.heard.keys().map(String::as_str))
                .filter(|p| carries(s.tables, p, vlan))
                .collect();
            for p in ports {
                open.insert(
                    (d.to_string(), p.to_string()),
                    (
                        None,
                        Some(format!(
                            "carries VLAN {vlan}, which the switch runs no spanning tree for"
                        )),
                    ),
                );
            }
        }
        let mut reasons: BTreeMap<Port, String> = BTreeMap::new();
        let mut unknown: BTreeSet<Port> = BTreeSet::new();
        for (p, (row, only_may)) in &open {
            if let Some(w) = only_may {
                reasons.insert(p.clone(), w.clone());
            }
            if let Some(w) = unseen(now, &all, tree, p, *row, of(p)) {
                unknown.insert(p.clone());
                reasons.entry(p.clone()).or_insert(w);
            }
        }
        if reasons.is_empty() {
            continue;
        }
        let joined: Vec<(&Port, &Port)> = cables
            .iter()
            .filter(|(a, b, ..)| open.contains_key(a) && open.contains_key(b))
            .map(|(a, b, ..)| (a, b))
            .collect();
        let mut ways = segments(&joined);
        // Every port whose far side is not known may meet every other there.
        ways.push(unknown);
        for p in rings(&ways).into_iter().flatten() {
            if let Some(w) = reasons.get(&p) {
                if w == HEARS_NOBODY {
                    say(&p.0, w.clone());
                } else if done.insert((p.clone(), w.clone())) {
                    let t = all[p.0.as_str()].tables;
                    let name = port_row(t, "interfaces", "port", &p.1)
                        .or_else(|| port_row(t, "stp_ports", "port", &p.1))
                        .map_or(p.1.as_str(), |r| get(r, "port"));
                    say(&p.0, format!("{name} {w}"));
                }
            }
        }
    }
    said.into_iter()
        .map(|(device, lines)| {
            let more = lines.len().saturating_sub(4);
            let mut text = lines[..lines.len().min(4)].join("; ");
            if more > 0 {
                text.push_str(&format!(
                    "; and {}",
                    crate::report::counted(more, "port more", "ports more")
                ));
            }
            NotChecked {
                device: device.to_string(),
                check: check.to_string(),
                why: format!("a ring could close there unseen: {text}"),
                ..Default::default()
            }
        })
        .collect()
}

/// The ports the frames of an open ring come in on: the ring's own, and
/// from there, switch by switch, each port that leads towards it. `links`:
/// port → the port at the other end.
pub(crate) fn reach(
    now: &Now,
    links: &BTreeMap<Port, Port>,
    ring: &BTreeSet<Port>,
) -> BTreeSet<Port> {
    let ring: BTreeSet<Port> = ring.iter().map(|(d, p)| cable_end(d, p)).collect();
    let switches: BTreeSet<String> = now
        .iter()
        .filter(|(_, t)| bridges(t) || told(t))
        .map(|(d, _)| d.to_lowercase())
        .collect();
    let mut out = ring.clone();
    let mut level: BTreeSet<String> = ring.into_iter().map(|(d, _)| d).collect();
    let mut been = level.clone();
    while !level.is_empty() {
        let mut next = BTreeSet::new();
        for (here, there) in links {
            if level.contains(&here.0) && !been.contains(&there.0) && switches.contains(&there.0) {
                out.insert(there.clone());
                next.insert(there.0.clone());
            }
        }
        been.extend(next.iter().cloned());
        level = next;
    }
    // A bundle's members are the bundle.
    for (d, t) in now {
        for r in rows(t, "bundles") {
            if out.contains(&cable_end(d, get(r, "bundle"))) {
                out.extend(
                    get(r, "members")
                        .split([',', ' '])
                        .filter(|m| !m.is_empty())
                        .map(|m| cable_end(d, m)),
                );
            }
        }
    }
    out
}
