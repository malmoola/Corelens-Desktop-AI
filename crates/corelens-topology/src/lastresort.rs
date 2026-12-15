//! Links no protocol advertises, as a last resort, each marked for what it
//! is. An interface description that names the far device and port by a
//! pattern the user gives is a link only where that device was collected
//! and has that port, and only where nothing else cabled either port: a
//! description is often stale and never beats a neighbour protocol or a
//! forwarding table. A link the user enters by hand replaces whatever
//! discovery drew on its ports.

use std::collections::BTreeSet;

use regex::Regex;

use crate::identity::Identities;
use crate::ifname::key;
use crate::links::Ports;
use crate::model::*;

/// Below a MAC-table inference (0.6): a description is what someone typed.
pub const DESCRIPTION_CONFIDENCE: f32 = 0.3;

/// The ports a cable already holds. The way out a default route names is
/// no cable and holds none.
fn taken(graph: &Graph) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    for l in graph.links.iter().filter(|l| l.kind.is_cable()) {
        for e in [&l.a, &l.b] {
            if let Some(p) = &e.port {
                out.insert((e.node.clone(), key(p)));
            }
        }
        if let Some(b) = &l.bundle {
            for (x, y) in &b.members {
                out.insert((l.a.node.clone(), key(x)));
                out.insert((l.b.node.clone(), key(y)));
            }
        }
    }
    out
}

/// The collected node a name points at.
fn collected(graph: &Graph, ids: &Identities, name: &str) -> Option<String> {
    ids.find(None, Some(name), Some(name), None)
        .filter(|id| {
            graph
                .node(id)
                .is_some_and(|n| n.kind == NodeKind::Collected)
        })
        .or_else(|| {
            graph
                .nodes
                .iter()
                .find(|n| n.kind == NodeKind::Collected && n.name.eq_ignore_ascii_case(name.trim()))
                .map(|n| n.id.clone())
        })
}

fn name_of(graph: &Graph, id: &str) -> String {
    graph
        .node(id)
        .map(|n| n.name.clone())
        .unwrap_or_else(|| id.to_string())
}

/// Links read from interface descriptions by `pattern`, whose named groups
/// `device` and `port` say the far end.
pub fn description_links(
    devices: &[&DeviceIn],
    graph: &mut Graph,
    ids: &Identities,
    pattern: &str,
) {
    let re = match Regex::new(pattern) {
        Ok(re)
            if re.capture_names().flatten().any(|n| n == "device")
                && re.capture_names().flatten().any(|n| n == "port") =>
        {
            re
        }
        Ok(_) => {
            graph.findings.push(Finding { kind: "description_pattern_invalid".into(), note: format!("The description pattern {pattern} has no (?P<device>…) and (?P<port>…) groups, so no link was read from descriptions"), nodes: vec![] });
            return;
        }
        Err(e) => {
            graph.findings.push(Finding { kind: "description_pattern_invalid".into(), note: format!("The description pattern {pattern} is not a regular expression ({e}), so no link was read from descriptions"), nodes: vec![] });
            return;
        }
    };
    let ports = Ports::of(devices, ids);
    let mut busy = taken(graph);
    let mut add = Vec::new();
    for d in devices {
        let Some(me) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        for r in d.rows("interface") {
            let (Some(name), Some(descr)) = (r.get("name"), r.get("descr")) else {
                continue;
            };
            let Some(c) = re.captures(descr.trim()) else {
                continue;
            };
            let (Some(dev), Some(port)) = (c.name("device"), c.name("port")) else {
                continue;
            };
            let Some(far) = collected(graph, ids, dev.as_str()) else {
                continue;
            };
            let (Some(mine), Some(theirs)) =
                (ports.find(&me, name), ports.find(&far, port.as_str()))
            else {
                continue;
            };
            if far == me
                || busy.contains(&(me.clone(), key(&mine)))
                || busy.contains(&(far.clone(), key(&theirs)))
            {
                continue;
            }
            busy.insert((me.clone(), key(&mine)));
            busy.insert((far.clone(), key(&theirs)));
            add.push(Link {
                a: End { node: me.clone(), port: Some(mine.clone()) },
                b: End { node: far.clone(), port: Some(theirs.clone()) },
                kind: LinkKind::Description,
                confidence: DESCRIPTION_CONFIDENCE,
                both_directions: false,
                bundle: None,
                evidence: vec![Evidence { device: d.device_id.clone(), command: r.command.clone(), note: format!("Description of {} {mine}, \"{}\", names {} {theirs}; read by the description pattern, not seen by any protocol", name_of(graph, &me), descr.trim(), name_of(graph, &far)) }],
            });
        }
    }
    graph.links.extend(add);
}

/// Links entered by hand. Each takes its two ports from whatever discovery
/// drew there; one naming a device the run did not collect, or a port its
/// interface table does not have, is reported and not drawn.
pub fn manual_links(
    devices: &[&DeviceIn],
    graph: &mut Graph,
    ids: &Identities,
    manual: &[crate::ManualLink],
) {
    let ports = Ports::of(devices, ids);
    for m in manual {
        let a = collected(graph, ids, &m.a);
        let b = collected(graph, ids, &m.b);
        let pa = a.as_ref().and_then(|a| ports.find_or_take(a, &m.a_port));
        let pb = b.as_ref().and_then(|b| ports.find_or_take(b, &m.b_port));
        let (Some(a), Some(b), Some(pa), Some(pb)) = (a, b, pa, pb) else {
            graph.findings.push(Finding {
                kind: "manual_link_unknown".into(),
                note: format!("The link entered by hand {} {} — {} {} names a device or port this run did not collect, so it is not drawn", m.a, m.a_port, m.b, m.b_port),
                nodes: vec![],
            });
            continue;
        };
        let ends = [(a.clone(), key(&pa)), (b.clone(), key(&pb))];
        let on_end = |e: &End| {
            e.port
                .as_deref()
                .is_some_and(|p| ends.contains(&(e.node.clone(), key(p))))
        };
        // Only cables give way: what a default route says of the port
        // is true whatever is plugged into it.
        graph.links.retain(|l| {
            !l.kind.is_cable()
                || !on_end(&l.a)
                    && !on_end(&l.b)
                    && !l.bundle.as_ref().is_some_and(|bd| {
                        bd.members.iter().any(|(x, y)| {
                            ends.contains(&(l.a.node.clone(), key(x)))
                                || ends.contains(&(l.b.node.clone(), key(y)))
                        })
                    })
        });
        graph.links.push(Link {
            a: End {
                node: a,
                port: Some(pa),
            },
            b: End {
                node: b,
                port: Some(pb),
            },
            kind: LinkKind::Manual,
            confidence: 1.0,
            both_directions: true,
            bundle: None,
            evidence: vec![Evidence {
                device: String::new(),
                command: String::new(),
                note: "Entered by hand; it replaces what discovery drew on these ports".into(),
            }],
        });
    }
}

/// After the rest of discovery: no other cable stays on a port a link
/// entered by hand holds.
pub fn keep_manual(graph: &mut Graph) {
    let ends: BTreeSet<(String, String)> = graph
        .links
        .iter()
        .filter(|l| l.kind == LinkKind::Manual)
        .flat_map(|l| [&l.a, &l.b])
        .filter_map(|e| e.port.as_deref().map(|p| (e.node.clone(), key(p))))
        .collect();
    graph.links.retain(|l| {
        l.kind == LinkKind::Manual
            || !l.kind.is_cable()
            || ![&l.a, &l.b].iter().any(|e| {
                e.port
                    .as_deref()
                    .is_some_and(|p| ends.contains(&(e.node.clone(), key(p))))
            })
    });
}
