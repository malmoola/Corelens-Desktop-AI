//! Switch-to-switch cables from the forwarding tables, for when no
//! neighbour protocol and no spanning tree names them (CDP and LLDP off, the
//! spanning-tree commands out of the account's reach).
//!
//! In a tree of switches, switch X learns another collected switch Y's own
//! MAC on the port that leads towards Y. Y is X's neighbour on that port
//! when no third collected switch Z lies between them, and Z lies between X
//! and Y when Z learns X on one port and Y on another. A port with one such
//! neighbour is a cable; with more than one, it reaches a segment nobody
//! collected (an unmanaged switch) and is left to what else is known.
//!
//! The far end is Y's port that learns X's own MAC, or, where Y never
//! learned X (an access switch learns little more than its gateway), the one
//! port of Y that learns what X learns everywhere but on that port: X's side
//! of the network. Tables are seldom complete, so a cable is drawn only when
//! both ends are known, on two ports nothing else already cables, at a
//! confidence below a neighbour protocol's. Where a cable is already drawn
//! between the same two ports, the forwarding tables add their agreement
//! to its evidence. A table's port is looked up among the device's own
//! interfaces first, because a table abbreviates (`XGE1/0/49`) what a
//! neighbour protocol writes in full.
//!
//! Each cable is also put to the union/intersection test VLAN by VLAN: the
//! MACs one end learns on its port are the far side of the network, the
//! MACs the other end learns on its own the near side, and the two sides of
//! one cable never share a MAC in a VLAN. A host learned on both ports
//! means something forwards between them that nobody collected (an
//! unmanaged switch, a hub, a bridging host): a cable the forwarding tables
//! would draw is not drawn and the review is told of the segment instead,
//! and a cable a neighbour protocol drew is reported as disagreeing with
//! the tables. This is the bridge-table reasoning of Lowekamp, O'Hallaron
//! and Gross, "Topology discovery for large Ethernet networks" (SIGCOMM
//! 2001), and of Breitbart et al., "Topology discovery in heterogeneous IP
//! networks" (INFOCOM 2000): two ports are directly connected only if
//! their address forwarding tables are disjoint and, where complete, cover
//! the network between them.

use std::collections::{BTreeMap, BTreeSet};

use crate::identity::Identities;
use crate::ifname::{key, mac};
use crate::links::Ports;
use crate::model::*;

/// Ports whose MACs are not a cable's far side.
fn not_a_port(port: &str) -> bool {
    let p = port.to_ascii_lowercase();
    p.is_empty()
        || p.starts_with("cpu")
        || p.starts_with("router")
        || p.starts_with("sup")
        || p.starts_with("vlan")
        || (p.starts_with("vl") && p[2..].chars().all(|c| c.is_ascii_digit()))
        || p == "drop"
        || p.starts_with("switch")
        || p.starts_with("stack")
        || corelens_discover::mac_table::is_tunnel_port(&p)
        || p.contains("peer-link")
}

/// One port's view: its name as printed and which MACs it learned, with the
/// row that said so for the first of each.
#[derive(Default)]
struct Port {
    name: String,
    macs: BTreeMap<String, (String, String)>,
    /// (VLAN, MAC) for every entry: the per-VLAN test's input.
    in_vlan: BTreeSet<(String, String)>,
}

/// The (VLAN, MAC) pairs two ports both learn, which no direct cable has.
fn shared(a: Option<&Port>, b: Option<&Port>) -> Vec<(String, String)> {
    match (a, b) {
        (Some(a), Some(b)) => a.in_vlan.intersection(&b.in_vlan).cloned().collect(),
        _ => Vec::new(),
    }
}

/// `VLAN 10: 000000000b01, 000000000b02`, a few at most.
fn describe(shared: &[(String, String)]) -> String {
    let mut by_vlan: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (v, m) in shared {
        by_vlan.entry(v.as_str()).or_default().push(m.as_str());
    }
    by_vlan
        .iter()
        .map(|(v, ms)| {
            let list = ms.iter().take(3).copied().collect::<Vec<_>>().join(", ");
            let more = if ms.len() > 3 {
                format!(" and {} more", ms.len() - 3)
            } else {
                String::new()
            };
            if v.is_empty() {
                format!("{list}{more}")
            } else {
                format!("VLAN {v}: {list}{more}")
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn fdb_links(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    // A MAC that is one collected switch's own, and only that one's.
    let mut owner: BTreeMap<String, Option<String>> = BTreeMap::new();
    for n in graph.nodes.iter().filter(|n| n.kind == NodeKind::Collected) {
        for m in &n.macs {
            owner
                .entry(m.clone())
                .and_modify(|o| *o = None)
                .or_insert_with(|| Some(n.id.clone()));
        }
    }
    let owner_of = |m: &str| owner.get(m).cloned().flatten();
    let ports = Ports::of(devices, ids);
    // node → port key → what it learned there.
    let mut table: BTreeMap<String, BTreeMap<String, Port>> = BTreeMap::new();
    for d in devices {
        let Some(sw) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        for r in d.rows("mac_table") {
            let (Some(m), Some(port)) = (r.get("mac").and_then(mac), r.first("interface")) else {
                continue;
            };
            if not_a_port(&port) {
                continue;
            }
            let port = ports.spelled(&sw, &port);
            let port = port.as_str();
            let t = r.get("type").unwrap_or("").to_ascii_lowercase();
            if not_a_port(port)
                || owner_of(&m).as_deref() == Some(sw.as_str())
                || (t.contains("static") && !t.contains("dynamic") && !t.contains("learn"))
            {
                continue;
            }
            let p = table
                .entry(sw.clone())
                .or_default()
                .entry(key(port))
                .or_default();
            if p.name.is_empty() {
                p.name = port.to_string();
            }
            let vlan = r.get("vlan").unwrap_or("").trim().to_string();
            p.in_vlan.insert((vlan, m.clone()));
            p.macs
                .entry(m)
                .or_insert_with(|| (d.device_id.clone(), r.command.clone()));
        }
    }
    // node → other switch → the ports it learns that switch's MACs on.
    let mut sees: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
    for (sw, ports) in &table {
        for (pk, p) in ports {
            for m in p.macs.keys() {
                if let Some(o) = owner_of(m).filter(|o| o != sw) {
                    sees.entry(sw.clone())
                        .or_default()
                        .entry(o)
                        .or_default()
                        .insert(pk.clone());
                }
            }
        }
    }
    let ports_of = |z: &str, x: &str| {
        sees.get(z)
            .and_then(|s| s.get(x))
            .cloned()
            .unwrap_or_default()
    };
    // A third switch learning the two on different ports lies between them.
    let between = |x: &str, y: &str| -> Option<String> {
        sees.keys()
            .filter(|z| z.as_str() != x && z.as_str() != y)
            .find(|z| {
                let (px, py) = (ports_of(z, x), ports_of(z, y));
                !px.is_empty() && !py.is_empty() && px.is_disjoint(&py)
            })
            .cloned()
    };
    // Ports a cable already uses: its ends, its bundle's name and members.
    let mut used: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (i, l) in graph.links.iter().enumerate() {
        for (e, bundle_name) in [
            (&l.a, l.bundle.as_ref().and_then(|b| b.a_name.clone())),
            (&l.b, l.bundle.as_ref().and_then(|b| b.b_name.clone())),
        ] {
            for p in e.port.iter().chain(bundle_name.iter()) {
                used.insert((e.node.clone(), key(p)), i);
            }
        }
        if let Some(b) = &l.bundle {
            for (x, y) in &b.members {
                used.insert((l.a.node.clone(), key(x)), i);
                used.insert((l.b.node.clone(), key(y)), i);
            }
        }
    }
    // Each port's neighbours: the switches learned there with none between.
    let mut found: BTreeSet<((String, String), (String, String))> = BTreeSet::new();
    for (x, ports) in &table {
        for (pk, p) in ports {
            let behind: BTreeSet<String> = p
                .macs
                .keys()
                .filter_map(|m| owner_of(m))
                .filter(|o| o != x)
                .collect();
            let near: Vec<&String> = behind.iter().filter(|y| between(x, y).is_none()).collect();
            let [y] = near[..] else { continue };
            // Y's port facing X: where it learns X, or else X's side.
            let mut far: BTreeSet<String> = ports_of(y, x);
            if far.is_empty() {
                let x_side: BTreeSet<&String> = ports
                    .iter()
                    .filter(|(k, _)| *k != pk)
                    .flat_map(|(_, q)| q.macs.keys())
                    .collect();
                far = table
                    .get(y)
                    .map(|yp| {
                        yp.iter()
                            .filter(|(_, q)| q.macs.keys().any(|m| x_side.contains(m)))
                            .map(|(k, _)| k.clone())
                            .collect()
                    })
                    .unwrap_or_default();
            }
            let Some(fk) = far.iter().next().filter(|_| far.len() == 1) else {
                continue;
            };
            let mut ends = [(x.clone(), pk.clone()), (y.clone(), fk.clone())];
            ends.sort();
            found.insert((ends[0].clone(), ends[1].clone()));
        }
    }
    // A port claimed by two cables is not known to be either.
    let mut claims: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (a, b) in &found {
        *claims.entry(a.clone()).or_default() += 1;
        *claims.entry(b.clone()).or_default() += 1;
    }
    let name_of = |n: &str| {
        graph
            .node(n)
            .map(|n| n.name.clone())
            .unwrap_or_else(|| n.to_string())
    };
    let port_name = |n: &str, k: &str| {
        table
            .get(n)
            .and_then(|t| t.get(k))
            .map(|p| p.name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| k.to_string())
    };
    let port_of = |end: &(String, String)| table.get(&end.0).and_then(|t| t.get(&end.1));
    let mut new_links = Vec::new();
    let mut agreed: Vec<(usize, Evidence)> = Vec::new();
    let mut segments: Vec<Finding> = Vec::new();
    for (a, b) in &found {
        if claims[a] > 1 || claims[b] > 1 {
            continue;
        }
        let both = shared(port_of(a), port_of(b));
        if !both.is_empty() {
            if !used.contains_key(a) && !used.contains_key(b) {
                segments.push(Finding {
                    kind: "fdb_shared_segment".into(),
                    note: format!(
                        "{} {} and {} {} face each other by their forwarding tables, but both learn {}: something uncollected forwards between them, so no cable is drawn",
                        name_of(&a.0),
                        port_name(&a.0, &a.1),
                        name_of(&b.0),
                        port_name(&b.0, &b.1),
                        describe(&both)
                    ),
                    nodes: vec![a.0.clone(), b.0.clone()],
                });
            }
            continue;
        }
        // The evidence: a MAC the one learned on its port that is the other's or on the other's side.
        let (an, bn) = (name_of(&a.0), name_of(&b.0));
        let row = |end: &(String, String), other: &str| -> Option<(String, String, String)> {
            let p = table.get(&end.0)?.get(&end.1)?;
            p.macs
                .iter()
                .find(|(m, _)| owner_of(m).as_deref() == Some(other))
                .or_else(|| p.macs.iter().next())
                .map(|(m, (dev, cmd))| (m.clone(), dev.clone(), cmd.clone()))
        };
        let (Some((ma, da, ca)), Some((mb, _, _))) = (row(a, &b.0), row(b, &a.0)) else {
            continue;
        };
        let (pa, pb) = (port_name(&a.0, &a.1), port_name(&b.0, &b.1));
        let evidence = Evidence { device: da, command: ca, note: format!("Forwarding tables: {an} learns {ma} on {pa} and {bn} learns {mb} on {pb}, and no collected switch learns the two on different ports") };
        match (used.get(a), used.get(b)) {
            (Some(i), Some(j)) if i == j => agreed.push((*i, evidence)),
            (None, None) => new_links.push(Link {
                a: End {
                    node: a.0.clone(),
                    port: Some(pa),
                },
                b: End {
                    node: b.0.clone(),
                    port: Some(pb),
                },
                kind: LinkKind::Fdb,
                confidence: 0.6,
                both_directions: true,
                bundle: None,
                evidence: vec![evidence],
            }),
            // One end already cabled elsewhere: the tables disagree with
            // what drew it, and say nothing new.
            _ => {}
        }
    }
    // A cable a neighbour protocol drew, put to the same test.
    for l in graph
        .links
        .iter()
        .filter(|l| matches!(l.kind, LinkKind::Cdp | LinkKind::Lldp) && l.a.node != l.b.node)
    {
        let (Some(pa), Some(pb)) = (&l.a.port, &l.b.port) else {
            continue;
        };
        let end = |n: &str, p: &str| (n.to_string(), key(&ports.spelled(n, p)));
        let both = shared(port_of(&end(&l.a.node, pa)), port_of(&end(&l.b.node, pb)));
        if both.is_empty() {
            continue;
        }
        let proto = if l.kind == LinkKind::Cdp {
            "CDP"
        } else {
            "LLDP"
        };
        segments.push(Finding {
            kind: "neighbor_fdb_disagree".into(),
            note: format!(
                "{proto} joins {} {pa} and {} {pb}, but both learn {}: the two ports' forwarding tables share hosts, so something between them forwards or the neighbour advertisement crossed a device that passes it on",
                name_of(&l.a.node),
                name_of(&l.b.node),
                describe(&both)
            ),
            nodes: vec![l.a.node.clone(), l.b.node.clone()],
        });
    }
    graph.findings.extend(segments);
    for (i, e) in agreed {
        if !graph.links[i]
            .evidence
            .iter()
            .any(|x| x.note.starts_with("Forwarding tables"))
        {
            graph.links[i].evidence.push(e);
        }
    }
    graph.links.extend(new_links);
}
