//! A controller's access points: a FortiGate's FortiAPs, a WLC's
//! APs, from the `ap` table. Each is a node — the same node a switch's
//! CDP/LLDP already made of it, when one did — with its address, MAC and
//! model. What an AP reports over its own LLDP about its wired port is a
//! cable to that switch port: the port ID where it is a usable name, else
//! the port description, each looked up among the switch's own ports where
//! the switch was collected. A switch nobody collected takes its model and
//! version from the description the AP heard, where no other row gave one.
//! The controller's tunnel to an AP is control, not a wire, and is not
//! drawn as a link: it is kept as what the controller manages.

use std::collections::BTreeSet;

use crate::identity::{stand_in_name, Identities};
use crate::ifname::{canonical, mac, port_id, PortId};
use crate::links::{model_and_version, Ports};
use crate::model::*;

/// The switch port an access point's own LLDP names. `nbr_port_id` is the
/// neighbour's port ID where that can be a name (never a MAC, never the
/// bare word a switch sends for every port); `nbr_port` is its port
/// description, which is the port's name on some switches and free text on
/// others. Among a collected switch's ports: the ID by name, the
/// description by name, then the description as the one port that carries
/// it. Where none of those is one of its ports, or the switch was not
/// collected, a named ID is the port, then the description, then an ID
/// that is a bare number (a port number on some switches, an interface
/// index on others).
fn switch_port(ports: &Ports, sw: &str, r: &Row) -> Option<String> {
    let raw = r.get("nbr_port_id");
    let (named, numbered) = match raw.map(port_id) {
        Some(PortId::Name(n)) if !n.eq_ignore_ascii_case("port") => (raw, None),
        Some(PortId::IfIndex(_)) => (None, raw),
        _ => (None, None),
    };
    let descr = r.get("nbr_port");
    if ports.known(sw) {
        let found = named
            .or(numbered)
            .and_then(|p| ports.find(sw, p))
            .or_else(|| descr.and_then(|p| ports.find(sw, p)))
            .or_else(|| descr.and_then(|p| ports.described(sw, p)));
        if found.is_some() {
            return found;
        }
    }
    named.or(descr).or(numbered).map(canonical)
}

pub fn access_points(devices: &[&DeviceIn], graph: &mut Graph, ids: &mut Identities) {
    let ports = Ports::of(devices, ids);
    for d in devices {
        let Some(controller) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        for r in d.rows("ap") {
            let Some(name) = r.get("ap_name") else {
                continue;
            };
            let ip = r.get("ap_ip");
            let m = r.get("ap_mac").and_then(mac);
            let serial = r
                .extra
                .get("serial")
                .and_then(|v| v.as_str())
                .map(str::to_ascii_uppercase);
            let id = match ids.find(m.as_deref(), ip, Some(name), serial.as_deref()) {
                Some(id) if id != controller => id,
                _ => {
                    // Keyed by what tells one AP from another: access
                    // points left with one default name are as many boxes
                    // as they have MACs.
                    let id = format!(
                        "ap-{}",
                        m.clone()
                            .or_else(|| serial.clone())
                            .or_else(|| ip.map(str::to_string))
                            .unwrap_or_else(|| crate::identity::name_key(name))
                    );
                    if !graph.nodes.iter().any(|n| n.id == id) {
                        graph.nodes.push(bare(&id, name));
                    }
                    id
                }
            };
            if let Some(n) = graph.nodes.iter_mut().find(|n| n.id == id) {
                if n.kind != NodeKind::Collected {
                    n.role = Some("ap".into());
                    // Known until now by a MAC or an address only.
                    if stand_in_name(&n.name) {
                        ids.rename(n, name);
                    }
                }
                if n.model.is_none() {
                    n.model = r.get("model").map(str::to_string);
                    n.platform = n.platform.clone().or_else(|| n.model.clone());
                }
                if n.mgmt_ip.is_none() {
                    n.mgmt_ip = ip.map(str::to_string);
                }
                if let Some(ip) = ip {
                    if !n.addresses.iter().any(|(a, _, _, _)| a == ip) {
                        n.addresses.push((ip.to_string(), None, None, true));
                    }
                }
                n.macs.extend(m.clone());
                n.serials.extend(serial.clone());
                let clone = n.clone();
                ids.index(&clone);
            }
            // The controller runs it, over a tunnel that is no cable.
            if id != controller {
                let evidence = Evidence {
                    device: d.device_id.clone(),
                    command: r.command.clone(),
                    note: format!("{name} is an access point this controller manages"),
                };
                crate::links::note_managed(graph, &controller, &id, "controller", None, evidence);
            }
            // The AP's own LLDP: the switch port it is plugged into.
            let Some(sw_name) = r.get("nbr_switch") else {
                continue;
            };
            // The switch by its chassis or address first — a CDP
            // device-id is often not the hostname the switch gave.
            let sw = ids
                .find(r.get("nbr_chassis"), r.get("nbr_ip"), Some(sw_name), None)
                .unwrap_or_else(|| {
                    let sid = format!("p-{}", crate::identity::name_key(sw_name));
                    if !graph.nodes.iter().any(|n| n.id == sid) {
                        let mut node = bare(&sid, sw_name);
                        node.macs = r
                            .get("nbr_chassis")
                            .and_then(mac)
                            .into_iter()
                            .collect::<BTreeSet<_>>();
                        ids.index(&node);
                        graph.nodes.push(node);
                    }
                    sid
                });
            if sw == id {
                continue;
            }
            if let Some(n) = graph
                .nodes
                .iter_mut()
                .find(|n| n.id == sw && n.kind == NodeKind::Neighbor)
            {
                if stand_in_name(&n.name) {
                    ids.rename(n, sw_name);
                }
                // What the access point heard the switch describe itself
                // as, where no row has described it yet.
                if n.platform.is_none() {
                    if let Some(p) = r.get("nbr_platform") {
                        let (model, version) = model_and_version(p);
                        n.platform = Some(p.to_string());
                        n.model = n.model.take().or(Some(model));
                        n.version = n.version.take().or(version);
                    }
                }
            }
            let port = switch_port(&ports, &sw, r);
            let already = graph
                .links
                .iter_mut()
                .find(|l| (l.a.node == sw && l.b.node == id) || (l.a.node == id && l.b.node == sw));
            let evidence = Evidence {
                device: d.device_id.clone(),
                command: r.command.clone(),
                note: format!(
                    "{name}'s LLDP, as its controller reports it, sees {sw_name}{}",
                    r.get("nbr_port")
                        .map(|p| format!(" on {p}"))
                        .unwrap_or_default()
                ),
            };
            match already {
                Some(l) => {
                    let sw_end = if l.a.node == sw { &mut l.a } else { &mut l.b };
                    if sw_end.port.is_none() {
                        sw_end.port = port;
                    }
                    l.evidence.push(evidence);
                }
                None => graph.links.push(Link {
                    a: End { node: sw, port },
                    b: End {
                        node: id.clone(),
                        port: r.get("local_port").map(canonical),
                    },
                    kind: LinkKind::Lldp,
                    confidence: 0.7,
                    both_directions: false,
                    bundle: None,
                    evidence: vec![evidence],
                }),
            }
        }
    }
}

fn bare(id: &str, name: &str) -> Node {
    Node {
        id: id.to_string(),
        name: name.to_string(),
        kind: NodeKind::Neighbor,
        os: None,
        role: None,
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
    }
}
