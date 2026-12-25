//! Ruckus (Brocade) FastIron: `show ip route`, `show lldp neighbors
//! detail` and `show span`.
//!
//! **Built from Ruckus's FastIron command reference** and, for the two
//! ntc-templates has a template for, held to that template's captures: the
//! template of the neighbours takes one only where its port ID is a MAC
//! address, and that of spanning tree only where the root port is one
//! number, where a stackable switch writes `1/2/1`.

use serde_json::{json, Map, Value};

/// `show ip route`: a number, the destination, the gateway (`DIRECT` for a
/// connected network), the port (`ve 99`, `1/2/1`), `distance/metric` and
/// the type, then on later releases the uptime.
pub fn ip_route(raw: &str) -> Vec<Value> {
    raw.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let at = f.iter().take(2).position(|w| {
                w.split_once('/').is_some_and(|(ip, len)| {
                    ip.parse::<std::net::IpAddr>().is_ok() && len.parse::<u8>().is_ok()
                })
            })?;
            let gateway = f.get(at + 1)?;
            // `1/1` before a word of letters: a port has two slashes on a
            // stackable switch and none on `ve 99`.
            let cost = (at + 3..f.len().saturating_sub(1)).rev().find(|i| {
                let pair = f[*i]
                    .split_once('/')
                    .is_some_and(|(a, b)| a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok());
                pair && f[i + 1].starts_with(|c: char| c.is_ascii_uppercase())
            })?;
            let (ad, metric) = f[cost].split_once('/')?;
            let kind = f[cost + 1];
            let mut m = Map::new();
            m.insert("prefix".into(), json!(f[at]));
            m.insert(
                "protocol".into(),
                json!(match kind.chars().next() {
                    Some('D') => "connected",
                    Some('S') => "static",
                    Some('O') => "ospf",
                    Some('B') => "bgp",
                    Some('R') => "rip",
                    Some('I') => "isis",
                    _ => kind,
                }),
            );
            m.insert("ad".into(), json!(ad));
            m.insert("metric".into(), json!(metric));
            if gateway.parse::<std::net::IpAddr>().is_ok() {
                m.insert("next_hop".into(), json!(gateway));
            }
            m.insert("interface".into(), json!(f[at + 2..cost].join(" ")));
            if let Some(up) = f.get(cost + 2).filter(|u| **u != "-") {
                m.insert("uptime".into(), json!(up));
            }
            Some(Value::Object(m))
        })
        .collect()
}

/// `show lldp neighbors detail`: `Local port: 1/2/1`, then for each
/// neighbour a line that names it and `+ <label>: <value>` lines.
pub fn lldp_detail(raw: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut port = String::new();
    for line in raw.lines() {
        let t = line.trim();
        let Some((key, value)) = t.trim_start_matches("+ ").split_once(':') else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim();
        // `Chassis ID (MAC address)`: what kind of ID it is, in brackets.
        let label = key.split('(').next().unwrap_or(key);
        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        match label.as_str() {
            "Local port" => port = value.to_string(),
            "Neighbor" if !port.is_empty() => {
                out.push(json!({"local_interface": port, "proto": "lldp"}));
            }
            _ => {
                let field = match label.as_str() {
                    "Chassis ID" => "chassis_id",
                    "Port ID" => "neighbor_interface",
                    "Port description" => "port_description",
                    "System name" => "neighbor_name",
                    "System description" => "platform",
                    "Enabled capabilities" => "capabilities",
                    "Management address" => "mgmt_address",
                    "Port VLAN ID" => "vlan",
                    _ => continue,
                };
                if let Some(Value::Object(m)) = out.last_mut() {
                    // The IPv4 address, where it gives one of each.
                    let later = field == "mgmt_address" && key.contains("IPv6");
                    if !value.is_empty() && !(later && m.contains_key(field)) {
                        m.entry(field).or_insert_with(|| json!(value));
                    }
                }
            }
        }
    }
    out
}

/// Twelve hexadecimal digits as a MAC address in the dotted form the rest
/// of FastIron prints.
fn dotted(hex: &str) -> Option<String> {
    (hex.len() == 12 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| format!("{}.{}.{}", &hex[..4], &hex[4..8], &hex[8..]))
}

/// `100002a062010000`: four hexadecimal digits of priority, then a MAC.
fn bridge_id(id: &str) -> Option<(String, String)> {
    if id.len() != 16 || !id.is_ascii() || id.bytes().all(|b| b == b'0') {
        return None;
    }
    let priority = u32::from_str_radix(&id[..4], 16).ok()?;
    let mac = dotted(&id[4..])?;
    Some((priority.to_string(), mac))
}

/// `show span`: for each VLAN that runs spanning tree its own bridge and
/// root, then a line for each port: number, priority, cost, state, forward
/// transitions, the designated cost, root and bridge. A port whose
/// designated bridge is not this switch and which forwards is the way to
/// the root.
pub fn span(raw: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut vlan = String::new();
    let mut own: Option<(String, String)> = None;
    let mut root_port = String::new();
    for line in raw.lines() {
        let t = line.trim();
        if let Some(v) = t.strip_prefix("STP instance owned by VLAN ") {
            vlan = v.trim().to_string();
            own = None;
            root_port.clear();
            continue;
        }
        let f: Vec<&str> = t.split_whitespace().collect();
        // `1 100002a062010000 2 1/2/1 8000 20 2 1 15 273640 3 029c9f620400`
        if f.len() >= 11 && f[0] == vlan && f[1].len() == 16 {
            let priority = u32::from_str_radix(f[4], 16).ok().map(|p| p.to_string());
            let mac = f.last().and_then(|m| dotted(m));
            own = priority.zip(mac);
            root_port = f[3].to_string();
            continue;
        }
        // `1/1/1 80 4 FORWARDING 1 2 100002a062010000 8000029c9f620400`
        if f.len() < 8 || f[7].len() != 16 || !f[0].starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let state = f[3].to_ascii_lowercase();
        if state == "disabled" {
            continue;
        }
        let mut m = Map::new();
        m.insert("instance".into(), json!(vlan));
        m.insert("interface".into(), json!(f[0]));
        m.insert("cost".into(), json!(f[2]));
        m.insert("state".into(), json!(state));
        if let Some((p, mac)) = &own {
            m.insert("bridge_priority".into(), json!(p));
            m.insert("bridge_mac".into(), json!(mac));
        }
        if let Some((_, mac)) = bridge_id(f[6]) {
            m.insert("root_mac".into(), json!(mac));
        }
        let designated = bridge_id(f[7]);
        let ours = designated.as_ref().map(|d| &d.1) == own.as_ref().map(|o| &o.1);
        m.insert(
            "role".into(),
            json!(if f[0] == root_port {
                "root"
            } else if ours {
                "designated"
            } else {
                "alternate"
            }),
        );
        if let Some((p, mac)) = designated {
            m.insert("designated_bridge_priority".into(), json!(p));
            m.insert("designated_bridge_mac".into(), json!(mac));
        }
        out.push(Value::Object(m));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(name: &str) -> String {
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../resources/templates/tests/brocade_fastiron/"
        );
        std::fs::read_to_string(format!("{dir}{name}")).unwrap()
    }

    /// FastIron 08's table, documentation addresses.
    #[test]
    fn a_route_has_its_gateway_port_distance_and_type() {
        let rows = ip_route("Total number of IP routes: 4\nType Codes - B:BGP D:Connected I:ISIS O:OSPF R:RIP S:Static; Cost - Dist/Metric\nBGP  Codes - i:iBGP e:eBGP\n        Destination        Gateway         Port          Cost          Type Uptime src-vrf\n1       0.0.0.0/0          192.0.2.1       ve 99         1/1           S    3d4h   -\n2       192.0.2.0/24       DIRECT          ve 99         0/0           D    3d4h   -\n3       198.51.100.0/24    192.0.2.9       1/1/12        110/20        Oi   2h3m   -\n4       203.0.113.0/24     192.0.2.9       12            20/0          Be   2h3m   -\n");
        assert_eq!(rows.len(), 4, "{rows:#?}");
        assert_eq!(
            rows[0],
            json!({"prefix": "0.0.0.0/0", "protocol": "static", "ad": "1", "metric": "1", "next_hop": "192.0.2.1", "interface": "ve 99", "uptime": "3d4h"})
        );
        assert_eq!(rows[1]["protocol"], "connected");
        assert!(rows[1].get("next_hop").is_none());
        assert_eq!(rows[2]["interface"], "1/1/12");
        assert_eq!(rows[2]["protocol"], "ospf");
        assert_eq!(rows[3]["protocol"], "bgp");
    }

    /// Every neighbour of the template's own captures is read, and one
    /// whose port ID is an interface name, which the template passes over.
    #[test]
    fn a_neighbour_is_read_whatever_kind_its_port_id_is() {
        let rows = lldp_detail(&capture(
            "show_lldp_neighbors_detail/brocade_fastiron_show_lldp_neighbors_detail.raw",
        ));
        assert_eq!(rows[0]["local_interface"], "1");
        assert_eq!(rows[0]["chassis_id"], "0024.38a5.5f00");
        assert_eq!(rows[0]["port_description"], "GigabitEthernet2/2");
        let more = lldp_detail(&capture(
            "show_lldp_neighbors_detail/brocade_fastiron_show_lldp_neighbors_detail1.raw",
        ));
        let named = more
            .iter()
            .find(|r| r["neighbor_interface"] == "Gigabit-Ethernet 1/A/1")
            .unwrap_or_else(|| panic!("{more:#?}"));
        assert_eq!(named["local_interface"], "1/1/2");
        let by_name = lldp_detail("Local port: 1/2/1\n  Neighbor: Ten-GigabitEthernet1/0/4, TTL 104 seconds\n    + Chassis ID (MAC address): 0200.5e00.0001\n    + Port ID (interface name): Ten-GigabitEthernet1/0/4\n    + System name         : \"core-one\"\n      Enabled capabilities: bridge, router\n    + Management address (IPv4): 192.0.2.1\n");
        assert_eq!(
            by_name,
            vec![
                json!({"local_interface": "1/2/1", "proto": "lldp", "chassis_id": "0200.5e00.0001", "neighbor_interface": "Ten-GigabitEthernet1/0/4", "neighbor_name": "core-one", "capabilities": "bridge, router", "mgmt_address": "192.0.2.1"})
            ]
        );
    }

    #[test]
    fn each_port_of_a_spanning_tree_has_its_role_and_the_bridge_it_hears() {
        let rows = span(&capture("show_span/brocade_fastiron_show_span.raw"));
        assert!(rows.len() >= 9, "{rows:#?}");
        let root = rows.iter().find(|r| r["role"] == "root").unwrap();
        assert_eq!(root["interface"], "20");
        assert_eq!(root["designated_bridge_priority"], "4096");
        assert_eq!(rows[0]["interface"], "3");
        assert_eq!(rows[0]["role"], "designated");
        assert_eq!(rows[0]["bridge_mac"], "001b.ed6b.2941");
        let stackable = span("STP instance owned by VLAN 1\n\nGlobal STP (IEEE 802.1D) Parameters:\n\n   1 100002005e000001 2    1/2/1 8000 20  2   1   15  273640   3    02005e000004\n\nPort STP Parameters:\n\n1/1/1  80   4     FORWARDING  1      2        100002005e000001 800002005e000004\n1/2/1  80   2     FORWARDING  1      0        100002005e000001 100002005e000001\n");
        assert_eq!(stackable.len(), 2, "{stackable:#?}");
        assert_eq!(stackable[1]["role"], "root");
        assert_eq!(stackable[1]["designated_bridge_mac"], "0200.5e00.0001");
    }
}
