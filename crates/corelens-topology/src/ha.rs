//! An HA pair's heartbeat cables. A FortiGate cluster member lists every
//! member's heartbeat ports with their byte counters; on a port that joins
//! two members, what the one sent the other received, in both directions,
//! to within the seconds between their reports. That is a heartbeat path
//! between the two ports. A switch between them would look the same, so the
//! link is drawn below a neighbour protocol's confidence and says so.

use std::collections::{BTreeMap, BTreeSet};

use crate::identity::Identities;
use crate::ifname::key;
use crate::model::*;

/// How far apart two counters of one stream may be, as a share of the larger:
/// the members report a few seconds apart.
const SKEW: f64 = 0.01;

struct Port {
    up: bool,
    rx: u64,
    tx: u64,
    device: String,
    command: String,
}

fn close(a: u64, b: u64) -> bool {
    let m = a.max(b) as f64;
    m > 0.0 && (a as f64 - b as f64).abs() <= m * SKEW
}

pub fn heartbeat_links(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    // serial → (port → what its member reported)
    let mut by_serial: BTreeMap<String, BTreeMap<String, Port>> = BTreeMap::new();
    for d in devices {
        if !ids.of_device.contains_key(&d.device_id) {
            continue;
        }
        for r in d
            .rows("ha_pair")
            .iter()
            .filter(|r| r.get("kind") == Some("heartbeat"))
        {
            let (Some(serial), Some(port)) = (r.get("serial"), r.get("peer_link")) else {
                continue;
            };
            let n = |k: &str| {
                r.extra
                    .get(k)
                    .and_then(|v| v.as_str())
                    .and_then(|v| v.trim().parse::<u64>().ok())
            };
            let (Some(rx), Some(tx)) = (n("rx_bytes"), n("tx_bytes")) else {
                continue;
            };
            by_serial
                .entry(serial.to_ascii_uppercase())
                .or_default()
                .entry(port.to_string())
                .or_insert(Port {
                    up: r.get("role") == Some("up"),
                    rx,
                    tx,
                    device: d.device_id.clone(),
                    command: r.command.clone(),
                });
        }
    }
    let node_of = |serial: &str| {
        graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Collected && n.serials.contains(serial))
            .map(|n| (n.id.clone(), n.name.clone()))
    };
    let serials: Vec<&String> = by_serial.keys().collect();
    let mut add = Vec::new();
    let mut done: BTreeSet<(String, String, String)> = BTreeSet::new();
    for (i, a) in serials.iter().enumerate() {
        for b in &serials[i + 1..] {
            let (Some((na, name_a)), Some((nb, name_b))) = (node_of(a), node_of(b)) else {
                continue;
            };
            if na == nb {
                continue;
            }
            for (port, pa) in &by_serial[*a] {
                let Some(pb) = by_serial[*b].get(port) else {
                    continue;
                };
                if !(pa.up && pb.up && close(pa.tx, pb.rx) && close(pa.rx, pb.tx)) {
                    continue;
                }
                if !done.insert((na.clone(), nb.clone(), key(port))) {
                    continue;
                }
                let taken = |node: &str| {
                    graph.links.iter().any(|l| {
                        [&l.a, &l.b].iter().any(|e| {
                            e.node == node && e.port.as_deref().is_some_and(|p| key(p) == key(port))
                        })
                    })
                };
                if taken(&na) || taken(&nb) {
                    continue;
                }
                add.push(Link {
                    a: End { node: na.clone(), port: Some(port.clone()) },
                    b: End { node: nb.clone(), port: Some(port.clone()) },
                    kind: LinkKind::Heartbeat,
                    confidence: 0.5,
                    both_directions: false,
                    bundle: None,
                    evidence: vec![
                        Evidence { device: pa.device.clone(), command: pa.command.clone(), note: format!("HA heartbeat: {name_a} {port} sent {} bytes and {name_b} {port} received {}; a switch between them would look the same", pa.tx, pb.rx) },
                        Evidence { device: pb.device.clone(), command: pb.command.clone(), note: format!("HA heartbeat: {name_b} {port} sent {} bytes and {name_a} {port} received {}", pb.tx, pa.rx) },
                    ],
                });
            }
        }
    }
    graph.links.extend(add);
}
