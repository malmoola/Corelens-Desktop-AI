//! UniFi switches, read from their own shell (BusyBox `ash` over SSH):
//! `mca-cli-op info`, `mca-dump` (the JSON the switch reports to its
//! controller), `swctrl` (the switch control utility) and the port and
//! VLAN lines of `/tmp/system.cfg`, the configuration the controller
//! pushes.
//!
//! **Written against a real capture**: a USW-Lite-8-PoE (Realtek RTL8380)
//! on firmware 7.6.11. The test fixtures keep each reply's layout exactly,
//! spacing included, with every name, serial, MAC and address replaced by
//! an invented one. The Broadcom-based models were not captured; their
//! replies may differ.
//!
//! Ports are named `Port N`, as `mca-dump` names them (`local_port_name`)
//! and the controller shows them; a name given in the controller is the
//! port's description.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

fn port_name(index: impl std::fmt::Display) -> String {
    format!("Port {index}")
}

/// A MAC in lower case; anything that is not one, unchanged.
fn mac_lower(s: &str) -> String {
    let hex = s.chars().filter(|c| c.is_ascii_hexdigit()).count();
    if hex == 12 && s.len() == 17 && s.chars().filter(|c| *c == ':').count() == 5 {
        s.to_ascii_lowercase()
    } else {
        s.to_string()
    }
}

/// `mca-cli-op info`: `Key: value` lines. Uptime is in seconds. The
/// controller's address in `Status` is left out; whether it is connected
/// is kept.
pub fn info(raw: &str) -> Vec<Value> {
    let mut m = Map::new();
    for line in raw.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        if v.is_empty() {
            continue;
        }
        let key = match k {
            "Model" => "model",
            "Version" => "version",
            "MAC Address" => "base_mac",
            "IP Address" => "mgmt_ip",
            "Hostname" => "hostname",
            "Uptime" => "uptime",
            "Status" => {
                let state = v.split(" (").next().unwrap_or(v);
                m.insert("controller_status".into(), json!(state));
                continue;
            }
            _ => continue,
        };
        let v = match key {
            "uptime" => v.trim_end_matches(" seconds").to_string(),
            "base_mac" => mac_lower(v),
            _ => v.to_string(),
        };
        m.insert(key.into(), json!(v));
    }
    m.insert("vendor".into(), json!("Ubiquiti"));
    if m.len() == 1 {
        Vec::new()
    } else {
        vec![Value::Object(m)]
    }
}

fn str_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// `mca-dump`: one JSON object. Rows for the device (identity, the
/// spanning-tree root and priority), its management address, each
/// front-panel port (`port_table`: link, speed, duplex, which is the
/// uplink), each port's spanning-tree role and state, and each LLDP
/// neighbour (`lldp_table`: chassis, port, port description and
/// management addresses, but no system name, which `swctrl lldp show`
/// has). The per-port MAC lists are left to `swctrl mac show`: the
/// uplink's here is incomplete. Nothing secret is read (`guest_token`,
/// the controller's address).
pub fn mca_dump(raw: &str) -> Vec<Value> {
    let Some(start) = raw.find('{') else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<Value>(raw[start..].trim_end()) else {
        return Vec::new();
    };
    let mut out = Vec::new();

    let mut dev = Map::new();
    dev.insert("_table".into(), json!("device"));
    dev.insert("vendor".into(), json!("Ubiquiti"));
    for (from, to) in [
        ("hostname", "hostname"),
        ("model_display", "model"),
        ("version", "version"),
        ("serial", "serial"),
        ("mac", "base_mac"),
        ("ip", "mgmt_ip"),
        ("uptime", "uptime"),
        ("root_switch", "stp_root"),
        ("stp_priority", "stp_priority"),
        ("gateway_ip", "gateway"),
    ] {
        if let Some(v) = doc.get(from).and_then(str_of) {
            let v = if to == "base_mac" || to == "stp_root" {
                mac_lower(&v)
            } else {
                v
            };
            dev.insert(to.into(), json!(v));
        }
    }
    out.push(Value::Object(dev));

    for intf in doc["if_table"].as_array().into_iter().flatten() {
        let (Some(name), Some(ip)) = (intf["name"].as_str(), intf["ip"].as_str()) else {
            continue;
        };
        if ip == "0.0.0.0" {
            continue;
        }
        let mut row = json!({"_table": "ip_address", "interface": name, "ip": ip});
        if let Some(mask) = intf["netmask"].as_str() {
            row["netmask"] = json!(mask);
        }
        out.push(row);
    }

    let root = doc
        .get("root_switch")
        .and_then(str_of)
        .map(|r| mac_lower(&r));
    for p in doc["port_table"].as_array().into_iter().flatten() {
        let Some(idx) = p["port_idx"].as_u64() else {
            continue;
        };
        let name = port_name(idx);
        let up = p["up"].as_bool().unwrap_or(false);
        let mut row = json!({
            "_table": "interface",
            "interface": name,
            "admin_status": if p["enable"].as_bool().unwrap_or(true) { "up" } else { "down" },
            "oper_status": if up { "up" } else { "down" },
        });
        if up {
            if let Some(speed) = p["speed"].as_u64() {
                row["speed"] = json!(speed.to_string());
            }
            row["duplex"] = json!(if p["full_duplex"].as_bool().unwrap_or(false) {
                "full"
            } else {
                "half"
            });
        }
        if let Some(media) = p["media"].as_str() {
            row["media"] = json!(media);
        }
        if p["is_uplink"].as_bool() == Some(true) {
            row["uplink"] = json!(true);
        }
        out.push(row);

        if let Some(role) = p["stp_role"].as_str() {
            let mut stp = json!({
                "_table": "stp",
                "instance": "0",
                "interface": name,
                "role": role,
            });
            if let Some(state) = p["stp_state"].as_str() {
                stp["state"] = json!(state);
            }
            if let Some(cost) = p.get("stp_pathcost").and_then(str_of) {
                stp["cost"] = json!(cost);
            }
            if let Some(r) = &root {
                stp["root_mac"] = json!(r);
            }
            if let Some(prio) = doc.get("stp_priority").and_then(str_of) {
                stp["bridge_priority"] = json!(prio);
            }
            // The bridge on the other end of the port, where it sends
            // BPDUs: who it is, not which side is designated.
            if let Some(peer) = p["stp_bridge_id"].as_str() {
                stp["peer_bridge_mac"] = json!(mac_lower(peer));
            }
            out.push(stp);
        }
    }

    for n in doc["lldp_table"].as_array().into_iter().flatten() {
        let local = n["local_port_name"]
            .as_str()
            .map(str::to_string)
            .or_else(|| n["local_port_idx"].as_u64().map(port_name));
        let (Some(local), Some(chassis)) = (local, n["chassis_id"].as_str()) else {
            continue;
        };
        let mut row = json!({
            "_table": "neighbor",
            "local_interface": local,
            "chassis_id": mac_lower(chassis),
            "proto": "lldp",
        });
        if let Some(port) = n["port_id"].as_str().filter(|s| !s.is_empty()) {
            row["neighbor_interface"] = json!(mac_lower(port));
        }
        if let Some(d) = n["port_descr"].as_str().filter(|s| !s.is_empty()) {
            row["neighbor_port_description"] = json!(d);
        }
        if let Some(ip) = n["mgmt_ips"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .find(|a| a.parse::<std::net::Ipv4Addr>().is_ok())
        {
            row["management_ip"] = json!(ip);
        }
        out.push(row);
    }
    out
}

/// `swctrl lldp show`: `Port  Chassis ID  Remote Port ID  System Name`,
/// unsorted, the only place a neighbour's system name is. Columns are
/// read where the header puts them; a system name runs past its column.
pub fn lldp(raw: &str) -> Vec<Value> {
    let mut cols: Option<(usize, usize, usize)> = None;
    let mut out = Vec::new();
    for line in raw.lines() {
        if let (Some(c), Some(p), Some(n)) = (
            line.find("Chassis ID"),
            line.find("Remote Port ID"),
            line.find("System Name"),
        ) {
            cols = Some((c, p, n));
            continue;
        }
        let Some((c, p, n)) = cols else { continue };
        let t = line.trim();
        if t.is_empty() || t.starts_with('-') {
            continue;
        }
        let Some(local) = t
            .split_whitespace()
            .next()
            .filter(|w| w.chars().all(|c| c.is_ascii_digit()))
        else {
            continue;
        };
        let cell = |from: usize, to: Option<usize>| -> String {
            let end = to.unwrap_or(line.len()).min(line.len());
            line.get(from.min(end)..end)
                .unwrap_or("")
                .trim()
                .to_string()
        };
        let (chassis, port, name) = if line.len() > n
            && line.as_bytes().get(n - 1) == Some(&b' ')
            && line.as_bytes().get(p - 1) == Some(&b' ')
        {
            (cell(c, Some(p)), cell(p, Some(n)), cell(n, None))
        } else {
            // A cell ran past its column: words in order instead.
            let w: Vec<&str> = t.split_whitespace().collect();
            (
                w.get(1).unwrap_or(&"").to_string(),
                w.get(2).unwrap_or(&"").to_string(),
                w.get(3..).map(|r| r.join(" ")).unwrap_or_default(),
            )
        };
        if chassis.is_empty() {
            continue;
        }
        let mut row = json!({
            "local_interface": port_name(local),
            "chassis_id": mac_lower(&chassis),
            "proto": "lldp",
        });
        if !port.is_empty() {
            row["neighbor_interface"] = json!(mac_lower(&port));
        }
        if !name.is_empty() {
            row["neighbor_name"] = json!(name);
        }
        out.push(row);
    }
    out
}

/// `swctrl mac show`: `port vlan mac-address ip-address hostname uptime
/// age wireless-type`, unsorted, then `Total number of entries: N`. The
/// address column is filled from snooping where the switch saw one, so a
/// row with one is also a MAC-to-address binding, as an ARP entry is; the
/// switch itself routes nothing.
pub fn mac_table(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        let [port, vlan, mac, rest @ ..] = &w[..] else {
            continue;
        };
        if !port.chars().all(|c| c.is_ascii_digit())
            || !vlan.chars().all(|c| c.is_ascii_digit())
            || mac.len() != 17
        {
            continue;
        }
        let mac = mac.to_ascii_lowercase();
        let interface = port_name(port);
        out.push(json!({"_table": "mac_table", "mac": mac, "vlan": vlan, "interface": interface, "type": "dynamic"}));
        if let Some(ip) = rest
            .first()
            .filter(|a| a.parse::<std::net::IpAddr>().is_ok())
        {
            out.push(json!({"_table": "arp", "ip": ip, "mac": mac, "interface": interface, "vlan": vlan, "seen_via": "ip snooping"}));
        }
    }
    out
}

/// `swctrl poe show`: the budget line, a two-line header and a dash line,
/// then a row per PoE port. The class may be two words (`Class 4`), so a
/// row is read from both ends.
pub fn poe(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut rows = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with("----") {
            rows = true;
            continue;
        }
        if !rows {
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        if w.len() < 10 || !w[0].chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let n = w.len();
        out.push(json!({
            "interface": port_name(w[0]),
            "admin": w[1].to_ascii_lowercase(),
            "mode": w[2],
            "max": w[3],
            "class": w[4..n - 5].join(" "),
            "oper": w[n - 5].to_ascii_lowercase(),
            "power_good": w[n - 4].to_ascii_lowercase(),
            "power": w[n - 3],
            "voltage": w[n - 2],
            "current_ma": w[n - 1],
        }));
    }
    out
}

/// The `switch.port.*` and `switch.vlan.*` lines of `/tmp/system.cfg`,
/// read on the switch with `grep` so the file's secrets (the SSH
/// password hash, the SNMP community and user, the controller's keys)
/// never leave it. VLANs are numbered by index (`switch.vlan.N.id` gives
/// the VLAN ID); `switch.vlan.N.mode` is every port's mode in it unless
/// `switch.vlan.N.port.P.mode` says otherwise for one port;
/// `switch.port.P.pvid` is the native VLAN, 1 when absent; a port's
/// `name` is the one the controller gave it. Rows: each VLAN, each port
/// (native VLAN, access or trunk, description) and a trunk row for each
/// port that carries tagged VLANs.
pub fn system_cfg(raw: &str) -> Vec<Value> {
    let mut vlan_ids: BTreeMap<u32, String> = BTreeMap::new();
    let mut vlan_mode: BTreeMap<u32, String> = BTreeMap::new();
    let mut port_mode: BTreeMap<(u32, u32), String> = BTreeMap::new();
    let mut ports: BTreeMap<u32, BTreeMap<String, String>> = BTreeMap::new();
    for line in raw.lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        let k: Vec<&str> = key.split('.').collect();
        match k[..] {
            ["switch", "vlan", n, "id"] => {
                if let Ok(n) = n.parse() {
                    vlan_ids.insert(n, value.to_string());
                }
            }
            ["switch", "vlan", n, "mode"] => {
                if let Ok(n) = n.parse() {
                    vlan_mode.insert(n, value.to_string());
                }
            }
            ["switch", "vlan", n, "port", p, "mode"] => {
                if let (Ok(n), Ok(p)) = (n.parse(), p.parse()) {
                    port_mode.insert((n, p), value.to_string());
                    ports.entry(p).or_default();
                }
            }
            ["switch", "port", p, field] => {
                if let Ok(p) = p.parse() {
                    ports
                        .entry(p)
                        .or_default()
                        .insert(field.to_string(), value.to_string());
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for id in vlan_ids.values() {
        out.push(json!({"_table": "vlan", "vlan_id": id}));
    }
    for (p, fields) in &ports {
        let name = port_name(p);
        let pvid = fields.get("pvid").cloned().unwrap_or_else(|| "1".into());
        // The VLANs a trunk carries, its native one among them, as a
        // Cisco switch lists those allowed on a trunk.
        let tagged: Vec<&str> = vlan_ids
            .iter()
            .filter(|(n, id)| {
                **id != pvid
                    && port_mode
                        .get(&(**n, *p))
                        .or(vlan_mode.get(n))
                        .map(String::as_str)
                        == Some("tagged")
            })
            .map(|(_, id)| id.as_str())
            .collect();
        let mut row = json!({
            "_table": "interface",
            "interface": name,
            "native_vlan": pvid,
            "mode": if tagged.is_empty() { "access" } else { "trunk" },
        });
        if let Some(label) = fields.get("name").filter(|l| **l != name) {
            row["description"] = json!(label);
        }
        out.push(row);
        if !tagged.is_empty() {
            let allowed: Vec<&str> = vlan_ids
                .values()
                .map(String::as_str)
                .filter(|id| *id == pvid || tagged.contains(id))
                .collect();
            out.push(json!({
                "_table": "trunk",
                "interface": name,
                "native_vlan": pvid,
                "allowed_vlans": allowed.join(","),
            }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_says_who_it_is_but_not_where_its_controller_is() {
        let raw = "
Model:       USW-Lite-8-PoE
Version:     7.6.11.17272
MAC Address: 02:5e:10:00:00:a8
IP Address:  10.40.0.12
Hostname:    ACC-SW-3
Uptime:      1802054 seconds
NTP:         Synchronized

Status:      Connected (http://unifi.example.net:8080/inform)
";
        assert_eq!(
            info(raw),
            vec![
                json!({"model": "USW-Lite-8-PoE", "version": "7.6.11.17272", "base_mac": "02:5e:10:00:00:a8",
                        "mgmt_ip": "10.40.0.12", "hostname": "ACC-SW-3", "uptime": "1802054",
                        "controller_status": "Connected", "vendor": "Ubiquiti"})
            ]
        );
        assert!(info("-sh: mca-cli-op: not found").is_empty());
    }

    const DUMP: &str = r#"{
        "guest_token": "not-a-real-token",
        "gateway_ip": "10.40.0.1",
        "hostname": "ACC-SW-3",
        "if_table": [
                {
                        "ip": "10.40.0.12",
                        "mac": "02:5e:10:00:00:a8",
                        "name": "eth0",
                        "netmask": "255.255.255.0",
                        "num_port": 8
                }
        ],
        "inform_url": "http://unifi.example.net:8080/inform",
        "ip": "10.40.0.12",
        "lldp_table": [
                {
                        "chassis_id": "02:5E:20:00:00:A2",
                        "is_wired": true,
                        "local_port_idx": 2,
                        "local_port_name": "Port 2",
                        "mgmt_ips": [
                                "fe80:0000:0000:0000:005e:20ff:fe00:00a0",
                                "10.40.0.21"
                        ],
                        "port_descr": "eth1",
                        "port_id": "02:5E:20:00:00:A0"
                },
                {
                        "chassis_id": "02:5E:30:00:00:80",
                        "is_wired": true,
                        "local_port_idx": 4,
                        "local_port_name": "Port 4",
                        "mgmt_ips": [
                                "10.40.0.7"
                        ],
                        "port_descr": "UPLINK-ACC-SW-3-Port4",
                        "port_id": "Gi0/1"
                },
                {
                        "chassis_id": "02:5E:40:00:00:48",
                        "is_wired": true,
                        "local_port_idx": 8,
                        "local_port_name": "Port 8",
                        "port_descr": "",
                        "port_id": "internal2"
                }
        ],
        "mac": "02:5e:10:00:00:a8",
        "model": "USL8LP",
        "model_display": "USW-Lite-8-PoE",
        "port_table": [
                {
                        "enable": true,
                        "full_duplex": false,
                        "is_uplink": false,
                        "media": "GE",
                        "port_idx": 1,
                        "speed": 0,
                        "stp_pathcost": 20000,
                        "stp_role": "disabled",
                        "stp_state": "disabled",
                        "up": false
                },
                {
                        "enable": true,
                        "full_duplex": true,
                        "is_uplink": true,
                        "media": "GE",
                        "port_idx": 8,
                        "speed": 1000,
                        "stp_bridge_id": "02:5e:40:00:00:43",
                        "stp_pathcost": 20000,
                        "stp_role": "designated",
                        "stp_state": "forwarding",
                        "up": true
                }
        ],
        "root_switch": "02:5e:10:00:00:a8",
        "serial": "025E100000A8",
        "stp_priority": 32768,
        "uptime": 1802068,
        "version": "7.6.11.17272"
}
"#;

    #[test]
    fn mca_dump_gives_the_device_its_ports_and_its_neighbours_addresses() {
        let rows = mca_dump(DUMP);
        let of = |t: &str| -> Vec<&Value> { rows.iter().filter(|r| r["_table"] == t).collect() };
        assert_eq!(
            of("device"),
            vec![
                &json!({"_table": "device", "vendor": "Ubiquiti", "hostname": "ACC-SW-3", "model": "USW-Lite-8-PoE",
                         "version": "7.6.11.17272", "serial": "025E100000A8", "base_mac": "02:5e:10:00:00:a8",
                         "mgmt_ip": "10.40.0.12", "uptime": "1802068", "stp_root": "02:5e:10:00:00:a8",
                         "stp_priority": "32768", "gateway": "10.40.0.1"})
            ]
        );
        assert_eq!(
            of("ip_address"),
            vec![
                &json!({"_table": "ip_address", "interface": "eth0", "ip": "10.40.0.12", "netmask": "255.255.255.0"})
            ]
        );
        assert_eq!(
            of("interface"),
            vec![
                &json!({"_table": "interface", "interface": "Port 1", "admin_status": "up", "oper_status": "down", "media": "GE"}),
                &json!({"_table": "interface", "interface": "Port 8", "admin_status": "up", "oper_status": "up",
                        "speed": "1000", "duplex": "full", "media": "GE", "uplink": true}),
            ]
        );
        assert_eq!(of("stp")[1]["peer_bridge_mac"], "02:5e:40:00:00:43");
        assert_eq!(of("stp")[1]["role"], "designated");
        assert_eq!(
            of("neighbor"),
            vec![
                &json!({"_table": "neighbor", "local_interface": "Port 2", "chassis_id": "02:5e:20:00:00:a2", "proto": "lldp",
                        "neighbor_interface": "02:5e:20:00:00:a0", "neighbor_port_description": "eth1", "management_ip": "10.40.0.21"}),
                &json!({"_table": "neighbor", "local_interface": "Port 4", "chassis_id": "02:5e:30:00:00:80", "proto": "lldp",
                        "neighbor_interface": "Gi0/1", "neighbor_port_description": "UPLINK-ACC-SW-3-Port4", "management_ip": "10.40.0.7"}),
                &json!({"_table": "neighbor", "local_interface": "Port 8", "chassis_id": "02:5e:40:00:00:48", "proto": "lldp",
                        "neighbor_interface": "internal2"}),
            ]
        );
        let text = serde_json::to_string(&rows).unwrap();
        assert!(!text.contains("not-a-real-token") && !text.contains("unifi.example.net"));
        assert!(mca_dump("-sh: mca-dump: not found").is_empty());
    }

    #[test]
    fn swctrl_names_each_neighbour_even_past_its_column() {
        let raw = "Port  Chassis ID           Remote Port ID     System Name
----- -------------------- ------------------ ------------------
   8  02:5E:40:00:00:48    internal2          EDGE-FW-1.corp.example.net
   4  02:5E:30:00:00:80    Gi0/1              CORE-SW-1.corp.example.net
   3  02:5E:50:00:02:68    02:5E:50:00:02:68  AP-LOBBY
";
        assert_eq!(
            lldp(raw),
            vec![
                json!({"local_interface": "Port 8", "chassis_id": "02:5e:40:00:00:48", "proto": "lldp",
                       "neighbor_interface": "internal2", "neighbor_name": "EDGE-FW-1.corp.example.net"}),
                json!({"local_interface": "Port 4", "chassis_id": "02:5e:30:00:00:80", "proto": "lldp",
                       "neighbor_interface": "Gi0/1", "neighbor_name": "CORE-SW-1.corp.example.net"}),
                json!({"local_interface": "Port 3", "chassis_id": "02:5e:50:00:02:68", "proto": "lldp",
                       "neighbor_interface": "02:5e:50:00:02:68", "neighbor_name": "AP-LOBBY"}),
            ]
        );
    }

    #[test]
    fn a_snooped_address_is_also_a_binding() {
        let raw = "port vlan mac-address       ip-address      hostname          uptime     age wireless-type
---- ---- ----------------- --------------- ---------------- ------- ------- -------------
   3   14 02:5e:60:00:75:37 10.41.14.4                       832465     122
   2    1 02:5e:20:00:00:a0                                  1801965     136
   8    1 02:5e:40:00:00:48 10.40.0.1                        1801961     110
Total number of entries: 3
";
        assert_eq!(
            mac_table(raw),
            vec![
                json!({"_table": "mac_table", "mac": "02:5e:60:00:75:37", "vlan": "14", "interface": "Port 3", "type": "dynamic"}),
                json!({"_table": "arp", "ip": "10.41.14.4", "mac": "02:5e:60:00:75:37", "interface": "Port 3", "vlan": "14", "seen_via": "ip snooping"}),
                json!({"_table": "mac_table", "mac": "02:5e:20:00:00:a0", "vlan": "1", "interface": "Port 2", "type": "dynamic"}),
                json!({"_table": "mac_table", "mac": "02:5e:40:00:00:48", "vlan": "1", "interface": "Port 8", "type": "dynamic"}),
                json!({"_table": "arp", "ip": "10.40.0.1", "mac": "02:5e:40:00:00:48", "interface": "Port 8", "vlan": "1", "seen_via": "ip snooping"}),
            ]
        );
    }

    #[test]
    fn a_two_word_class_does_not_shift_the_power_readings() {
        let raw = "Total Power Limit(mW): 52000

Port  OpMode      HpMode    PwrLimit   Class   PoEPwr  PwrGood  Power(W)  Voltage(V)  Current(mA)
                              (mW)
----  ------  ------------  --------  -------  ------  -------  --------  ----------  -----------
   1     Off        Dot3at     30160  Unknown     Off      Bad      0.00        0.00         0.00
   2    Auto        Dot3at     30160  Class 4      On     Good      9.63       52.34       184.00
";
        assert_eq!(
            poe(raw),
            vec![
                json!({"interface": "Port 1", "admin": "off", "mode": "Dot3at", "max": "30160", "class": "Unknown",
                       "oper": "off", "power_good": "bad", "power": "0.00", "voltage": "0.00", "current_ma": "0.00"}),
                json!({"interface": "Port 2", "admin": "auto", "mode": "Dot3at", "max": "30160", "class": "Class 4",
                       "oper": "on", "power_good": "good", "power": "9.63", "voltage": "52.34", "current_ma": "184.00"}),
            ]
        );
    }

    #[test]
    fn each_port_s_vlans_follow_the_vlan_default_unless_the_port_overrides_it() {
        let raw = "switch.vlan.1.id=1
switch.vlan.1.mode=untagged
switch.vlan.1.status=enabled
switch.vlan.2.id=30
switch.vlan.2.mode=tagged
switch.vlan.2.status=enabled
switch.vlan.3.id=40
switch.vlan.3.mode=tagged
switch.vlan.3.status=enabled
switch.port.1.name=Lobby
switch.port.1.pvid=40
switch.port.1.poe=auto
switch.vlan.1.port.1.mode=tagged
switch.vlan.3.port.1.mode=untagged
switch.port.2.name=Port 2
switch.port.2.poe=auto
switch.port.3.name=Port 3
switch.vlan.2.port.3.mode=untagged
switch.vlan.3.port.3.mode=untagged
";
        assert_eq!(
            system_cfg(raw),
            vec![
                json!({"_table": "vlan", "vlan_id": "1"}),
                json!({"_table": "vlan", "vlan_id": "30"}),
                json!({"_table": "vlan", "vlan_id": "40"}),
                json!({"_table": "interface", "interface": "Port 1", "native_vlan": "40", "mode": "trunk", "description": "Lobby"}),
                json!({"_table": "trunk", "interface": "Port 1", "native_vlan": "40", "allowed_vlans": "1,30,40"}),
                json!({"_table": "interface", "interface": "Port 2", "native_vlan": "1", "mode": "trunk"}),
                json!({"_table": "trunk", "interface": "Port 2", "native_vlan": "1", "allowed_vlans": "1,30,40"}),
                json!({"_table": "interface", "interface": "Port 3", "native_vlan": "1", "mode": "access"}),
            ]
        );
    }
}
