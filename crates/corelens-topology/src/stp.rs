//! Cables from spanning tree. On every segment one bridge is designated and
//! sends the BPDUs; each other bridge's port there records that bridge's ID
//! and port ID as its designated bridge and port. A port whose designated
//! bridge is another collected switch therefore faces that switch's port,
//! with CDP and LLDP off and across a switch that runs no spanning tree
//! (which floods BPDUs). Two or more ports, on different switches, that hear
//! the same designated port share one segment: something unmanaged joins
//! them, drawn as an unknown switch. A cable CDP or LLDP already drew gets
//! the spanning-tree row as more evidence, as does a segment they drew
//! where they leaked across it; one they contradict is left alone.

use std::collections::{BTreeMap, BTreeSet};

use crate::identity::Identities;
use crate::ifname::{canonical, key, mac};
use crate::model::*;

fn extra<'a>(r: &'a Row, k: &str) -> Option<&'a str> {
    r.extra
        .get(k)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// `128.48` → `48`: the port number, the part a port's priority does not change.
fn port_number(id: &str) -> Option<String> {
    let n = id.rsplit('.').next()?.trim();
    (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        .then(|| n.trim_start_matches('0').to_string())
}

struct Heard {
    node: String,
    port: String,
    evidence: Evidence,
}

pub fn stp_links(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    // Each bridge MAC → the one collected node that reports it as its own.
    let mut bridge_of: BTreeMap<String, Option<String>> = BTreeMap::new();
    // (node, port number) → the port.
    let mut port_of: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut own: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for d in devices {
        let Some(node) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        for r in d.rows("stp") {
            if let Some(m) = extra(r, "bridge_mac").and_then(mac) {
                own.entry(node.clone()).or_default().insert(m.clone());
                let slot = bridge_of.entry(m).or_insert_with(|| Some(node.clone()));
                if slot.as_ref() != Some(node) {
                    *slot = None;
                }
            }
            if let (Some(n), Some(p)) = (
                extra(r, "port_id").and_then(port_number),
                r.get("interface"),
            ) {
                port_of
                    .entry((node.clone(), n))
                    .or_insert_with(|| canonical(p));
            }
        }
    }
    // (designated node, its port) → the ports that hear it.
    let mut heard: BTreeMap<(String, String), Vec<Heard>> = BTreeMap::new();
    for d in devices {
        let Some(node) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        let mine = own.get(node).cloned().unwrap_or_default();
        for r in d.rows("stp") {
            let (Some(dmac), Some(dport), Some(port)) = (
                extra(r, "designated_bridge_mac").and_then(mac),
                extra(r, "designated_port_id"),
                r.get("interface"),
            ) else {
                continue;
            };
            if mine.contains(&dmac) {
                continue;
            }
            let Some(Some(far)) = bridge_of.get(&dmac) else {
                continue;
            };
            if far == node {
                continue;
            }
            let Some(far_port) =
                port_number(dport).and_then(|n| port_of.get(&(far.clone(), n)).cloned())
            else {
                continue;
            };
            let list = heard.entry((far.clone(), far_port.clone())).or_default();
            if list
                .iter()
                .any(|h| &h.node == node && key(&h.port) == key(port))
            {
                continue;
            }
            let instance = r.get("instance").unwrap_or("its instance");
            let far_name = graph.node(far).map(|n| n.name.clone()).unwrap_or_default();
            list.push(Heard {
                node: node.clone(),
                port: canonical(port),
                evidence: Evidence { device: d.device_id.clone(), command: r.command.clone(), note: format!("STP says {port} ({instance}) hears {far_name}'s bridge {dmac} on its port {dport}, {far_port}") },
            });
        }
    }
    let at = |l: &Link, node: &str, port: &str| -> bool {
        [&l.a, &l.b]
            .iter()
            .any(|e| e.node == node && e.port.as_deref().is_some_and(|p| key(p) == key(port)))
            || l.bundle.as_ref().is_some_and(|b| {
                b.members.iter().any(|(x, y)| {
                    (l.a.node == node && key(x) == key(port))
                        || (l.b.node == node && key(y) == key(port))
                })
            })
    };
    for ((far, far_port), hearers) in heard {
        let switches: BTreeSet<&String> = hearers.iter().map(|h| &h.node).collect();
        if switches.len() == 1 && hearers.len() == 1 {
            let h = &hearers[0];
            // A cable CDP or LLDP drew: one more piece of evidence.
            if let Some(l) = graph
                .links
                .iter_mut()
                .find(|l| at(l, &h.node, &h.port) && at(l, &far, &far_port))
            {
                l.evidence.push(h.evidence.clone());
                continue;
            }
            // Either end already cabled elsewhere: the protocols disagree, and
            // the neighbour protocols are the better witness.
            if graph
                .links
                .iter()
                .any(|l| at(l, &h.node, &h.port) || at(l, &far, &far_port))
            {
                continue;
            }
            graph.links.push(Link {
                a: End {
                    node: far.clone(),
                    port: Some(far_port.clone()),
                },
                b: End {
                    node: h.node.clone(),
                    port: Some(h.port.clone()),
                },
                kind: LinkKind::Stp,
                confidence: 0.8,
                both_directions: false,
                bundle: None,
                evidence: vec![h.evidence.clone()],
            });
            continue;
        }
        // One port heard on several switches' ports: a shared segment.
        // Where CDP or LLDP leaked across it and already drew it as one
        // unknown switch on every one of these ports, these rows agree.
        let unknown_at = |graph: &Graph, node: &str, port: &str| -> Option<String> {
            graph
                .links
                .iter()
                .filter(|l| at(l, node, port))
                .find_map(|l| {
                    let other = if l.a.node == node {
                        &l.b.node
                    } else {
                        &l.a.node
                    };
                    graph
                        .node(other)
                        .filter(|n| n.kind == NodeKind::UnknownSwitch)
                        .map(|n| n.id.clone())
                })
        };
        if let Some(seg) = unknown_at(graph, &far, &far_port).filter(|seg| {
            hearers
                .iter()
                .all(|h| unknown_at(graph, &h.node, &h.port).as_ref() == Some(seg))
        }) {
            let all: Vec<Evidence> = hearers.iter().map(|h| h.evidence.clone()).collect();
            for l in graph
                .links
                .iter_mut()
                .filter(|l| l.a.node == seg || l.b.node == seg)
            {
                if at(l, &far, &far_port) {
                    l.evidence.extend(all.iter().cloned());
                } else if let Some(h) = hearers.iter().find(|h| at(l, &h.node, &h.port)) {
                    l.evidence.push(h.evidence.clone());
                }
            }
            continue;
        }
        if hearers
            .iter()
            .any(|h| graph.links.iter().any(|l| at(l, &h.node, &h.port)))
            || graph.links.iter().any(|l| at(l, &far, &far_port))
        {
            continue;
        }
        let far_name = graph.node(&far).map(|n| n.name.clone()).unwrap_or_default();
        let id = format!("u-{}-{}", far.trim_start_matches("n-"), key(&far_port));
        graph.nodes.push(Node {
            id: id.clone(),
            name: format!("Unmanaged switch on {far_name} {far_port}"),
            kind: NodeKind::UnknownSwitch,
            os: None,
            role: Some("switch".into()),
            model: None,
            version: None,
            serials: BTreeSet::new(),
            macs: BTreeSet::new(),
            addresses: Vec::new(),
            mgmt_ip: None,
            stack_kind: None,
            members: Vec::new(),
            pair: None,
            device_ids: Vec::new(),
            platform: None,
            capabilities: Vec::new(),
            routes: Vec::new(),
        });
        let all: Vec<Evidence> = hearers.iter().map(|h| h.evidence.clone()).collect();
        graph.links.push(Link {
            a: End {
                node: far.clone(),
                port: Some(far_port.clone()),
            },
            b: End {
                node: id.clone(),
                port: None,
            },
            kind: LinkKind::Stp,
            confidence: 0.7,
            both_directions: false,
            bundle: None,
            evidence: all,
        });
        for h in hearers {
            graph.links.push(Link {
                a: End {
                    node: h.node.clone(),
                    port: Some(h.port.clone()),
                },
                b: End {
                    node: id.clone(),
                    port: None,
                },
                kind: LinkKind::Stp,
                confidence: 0.7,
                both_directions: false,
                bundle: None,
                evidence: vec![h.evidence],
            });
        }
    }
}
