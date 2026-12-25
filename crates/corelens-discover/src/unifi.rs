//! UniFi switches, read from their own shell (BusyBox `ash` over SSH):
//! `mca-cli-op info`, `mca-dump` (the JSON the switch reports to its
//! controller), `swctrl` (the switch control utility) and the port and
//! VLAN lines of `/tmp/system.cfg`, the configuration the controller
//! pushes. Every one of them reads; none changes anything on the switch.
//!
//! **One parser for both engines.** The readers below turn each reply
//! into rows, which is what the catalog collector stores; the classic
//! crawler reads the same rows through the adaptors after them
//! ([`identity`], [`neighbours`], [`mac_entries`], [`bindings`],
//! [`addresses`], [`ports`], [`port_vlans`], [`vlans`],
//! [`spanning_tree`]), so a layout is understood in one place.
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
use std::net::Ipv4Addr;

use serde_json::{json, Map, Value};

use crate::mac_table::MacEntry;
use crate::stp::{StpInstance, StpPort};
use crate::types::{DeviceAddress, DeviceClass, Neighbor, Protocol};
use crate::vlans::{PortStatus, PortVlans, Vlan};

/// Who the switch is: the command it is recognised by.
pub const INFO: &str = "mca-cli-op info";
/// What it reports to its controller: identity, ports, addresses, and each
/// LLDP neighbour's port and management address.
pub const DUMP: &str = "mca-dump";
/// Each LLDP neighbour's system name.
pub const LLDP: &str = "swctrl lldp show";
/// Every MAC it has learned, with the address it saw each use.
pub const MACS: &str = "swctrl mac show";
/// The port and VLAN lines of the configuration its controller pushed:
/// each port's name and native VLAN and which VLANs it carries. Found on
/// the switch, so nothing else of that file is read.
pub const CONFIG: &str = "grep -e ^switch.port. -e ^switch.vlan. /tmp/system.cfg";

/// Whether a reply is a UniFi switch's `mca-cli-op info`: its `Model:`
/// line names a switch (`US-8-60W`, `USW-Lite-8-PoE`) and the lines for
/// its MAC and its name are there. An access point and a gateway answer
/// the command too, with their own models, and have no `swctrl`.
pub fn is_switch_info(reply: &str) -> bool {
    let value = |label: &str| {
        reply.lines().find_map(|l| {
            l.trim_start()
                .strip_prefix(label)
                .and_then(|v| v.strip_prefix(':'))
                .map(str::trim)
        })
    };
    value("Model").is_some_and(|m| m.starts_with("US"))
        && value("MAC Address").is_some()
        && value("Hostname").is_some()
}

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

/// `mca-dump`: one JSON object. Rows for the device (identity, its
/// second MAC, the spanning-tree root and priority), its management
/// address, each
/// front-panel port (`port_table`: link, speed, duplex, which is the
/// uplink), each port's spanning-tree role and state, and each LLDP
/// neighbour (`lldp_table`: chassis, port, port description and
/// management addresses, but no system name, which `swctrl lldp show`
/// has). The per-port MAC lists are left to `swctrl mac show`: the
/// uplink's here is incomplete. Nothing secret is read (`guest_token`,
/// the controller's address).
///
/// `service_mac` is a second MAC of the switch's own, one above its base
/// MAC on the switch this was written against: its neighbours learn it on
/// the port facing the switch, and it is no interface's in `if_table`, so
/// it is kept on the device row under the name the switch gives it.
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
        ("service_mac", "service_mac"),
        ("ip", "mgmt_ip"),
        ("uptime", "uptime"),
        ("root_switch", "stp_root"),
        ("stp_priority", "stp_priority"),
        ("gateway_ip", "gateway"),
    ] {
        if let Some(v) = doc.get(from).and_then(str_of) {
            let v = if to == "base_mac" || to == "service_mac" || to == "stp_root" {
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

fn text(row: &Value, key: &str) -> Option<String> {
    row.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn of_table<'a>(rows: &'a [Value], table: &'a str) -> impl Iterator<Item = &'a Value> {
    rows.iter().filter(move |r| r["_table"] == table)
}

/// What a UniFi switch says of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    /// The name it was given, which its prompt follows with a model code
    /// and the firmware (`ACC-SW-3-US.7.6.11#`).
    pub hostname: Option<String>,
    /// As it is sold and shown: `USW-Lite-8-PoE`.
    pub model: Option<String>,
    pub version: Option<String>,
    pub serial: Option<String>,
    pub base_mac: Option<String>,
    /// Its second MAC, where `mca-dump` names one.
    pub service_mac: Option<String>,
    /// Where it sends what is not on its own network.
    pub gateway: Option<String>,
    pub uptime_seconds: Option<u64>,
}

/// The switch's identity from `mca-cli-op info`, and from `mca-dump` what
/// only that holds: the serial, the second MAC and the gateway. Either
/// reply alone gives what it has.
pub fn identity(info_reply: &str, dump_reply: &str) -> Identity {
    let dump = mca_dump(dump_reply);
    let rows: Vec<Value> = info(info_reply)
        .into_iter()
        .chain(of_table(&dump, "device").cloned())
        .collect();
    let first = |key: &str| rows.iter().find_map(|r| text(r, key));
    Identity {
        hostname: first("hostname"),
        model: first("model"),
        version: first("version"),
        serial: first("serial"),
        base_mac: first("base_mac"),
        service_mac: first("service_mac"),
        gateway: first("gateway"),
        uptime_seconds: first("uptime").and_then(|u| u.parse().ok()),
    }
}

/// The switch's own addresses: each interface's in `mca-dump`, or, with
/// no such reply, the one `mca-cli-op info` states. The address it was
/// reached on and the one it calls its own are its management address.
pub fn addresses(info_reply: &str, dump_reply: &str, reached_on: &str) -> Vec<DeviceAddress> {
    let stated = info(info_reply).first().and_then(|r| text(r, "mgmt_ip"));
    let dump = mca_dump(dump_reply);
    let mut found: Vec<DeviceAddress> = of_table(&dump, "ip_address")
        .filter_map(|r| {
            let ip = text(r, "ip")?;
            Some(DeviceAddress {
                is_management: ip == reached_on || stated.as_deref() == Some(ip.as_str()),
                interface: text(r, "interface"),
                ip,
            })
        })
        .collect();
    if found.is_empty() {
        found.extend(stated.map(DeviceAddress::management));
    }
    found
}

/// One LLDP neighbour, as the two replies describe it between them.
struct Heard {
    local: String,
    chassis: String,
    port: Option<String>,
    port_description: Option<String>,
    name: Option<String>,
    address: Option<String>,
}

/// The LLDP neighbours, each once. `mca-dump` has a neighbour's port, its
/// port's description and its management address and not its name;
/// `swctrl lldp show` has its name and no address. The two are one
/// neighbour where the local port and the chassis are the same, and either
/// reply alone gives what it has. A neighbour is named by its chassis
/// where neither reply names it.
pub fn neighbours(dump_reply: &str, lldp_reply: &str) -> Vec<Neighbor> {
    let dump = mca_dump(dump_reply);
    let names = lldp(lldp_reply);
    let mut heard: Vec<Heard> = Vec::new();
    for row in of_table(&dump, "neighbor").chain(&names) {
        let (Some(local), Some(chassis)) = (text(row, "local_interface"), text(row, "chassis_id"))
        else {
            continue;
        };
        let at = heard
            .iter()
            .position(|h| h.local == local && h.chassis == chassis)
            .unwrap_or_else(|| {
                heard.push(Heard {
                    local,
                    chassis,
                    port: None,
                    port_description: None,
                    name: None,
                    address: None,
                });
                heard.len() - 1
            });
        let h = &mut heard[at];
        let keep = |slot: &mut Option<String>, key: &str| {
            if slot.is_none() {
                *slot = text(row, key);
            }
        };
        keep(&mut h.port, "neighbor_interface");
        keep(&mut h.port_description, "neighbor_port_description");
        keep(&mut h.name, "neighbor_name");
        keep(&mut h.address, "management_ip");
    }
    heard
        .into_iter()
        .map(|h| {
            let port_mac = h.port.as_deref().and_then(crate::arp::normalise_mac);
            let chassis_mac = crate::arp::normalise_mac(&h.chassis);
            let device_id = h.name.unwrap_or_else(|| h.chassis.clone());
            // The port's own MAC is the one its frames come from, and the
            // one a MAC table has when the chassis MAC is not in it.
            let peer_mac = h
                .port
                .clone()
                .filter(|_| port_mac.is_some() && port_mac != chassis_mac);
            Neighbor {
                short_name: crate::cdp::short_name(&device_id),
                device_id,
                addresses: h
                    .address
                    .into_iter()
                    .map(DeviceAddress::management)
                    .collect(),
                local_interface: Some(h.local),
                // A port id that is a MAC says less than the port's
                // description does; a port id that is a name is the port,
                // and its description is what somebody typed on it.
                remote_interface: match (h.port, h.port_description) {
                    (Some(_), Some(described)) if port_mac.is_some() => Some(described),
                    (port, described) => port.or(described),
                },
                platform: None,
                capabilities: Vec::new(),
                version: None,
                // Neither reply carries the neighbour's capabilities or
                // its description.
                class: DeviceClass::Unknown,
                discovered_by: Protocol::Lldp,
                serial: None,
                vendor: crate::oui::vendor(&h.chassis).map(str::to_string),
                peer_mac,
                chassis_id: Some(h.chassis),
                address_source: None,
            }
        })
        .collect()
}

/// The MAC table of `swctrl mac show`, each entry on `Port N`.
pub fn mac_entries(reply: &str) -> Vec<MacEntry> {
    let rows = mac_table(reply);
    of_table(&rows, "mac_table")
        .filter_map(|r| {
            Some(MacEntry {
                mac: crate::arp::normalise_mac(r["mac"].as_str()?)?,
                port: text(r, "interface")?,
                vlan: text(r, "vlan"),
            })
        })
        .collect()
}

/// Each MAC with every IPv4 address `swctrl mac show` saw it use, in the
/// order listed: what an ARP table is on a device that routes. A firewall
/// routing between VLANs is one MAC with an address in each.
pub fn bindings(reply: &str) -> Vec<(String, Vec<Ipv4Addr>)> {
    let rows = mac_table(reply);
    let mut seen: Vec<(String, Vec<Ipv4Addr>)> = Vec::new();
    for r in of_table(&rows, "arp") {
        let (Some(mac), Some(ip)) = (
            r["mac"].as_str().and_then(crate::arp::normalise_mac),
            r["ip"].as_str().and_then(|a| a.parse::<Ipv4Addr>().ok()),
        ) else {
            continue;
        };
        if ip.is_unspecified() || ip.is_broadcast() {
            continue;
        }
        match seen.iter_mut().find(|(m, _)| *m == mac) {
            Some((_, ips)) if ips.contains(&ip) => {}
            Some((_, ips)) => ips.push(ip),
            None => seen.push((mac, vec![ip])),
        }
    }
    seen
}

/// Every front-panel port as a port list has it: `mca-dump` says which
/// are enabled and up, and an up port's speed and duplex; the configured
/// lines say what each was named and which VLAN it is in. A port is listed
/// where its state is known, so without `mca-dump` there are none, and
/// without the configured lines a port has no description and no VLAN.
/// Speed is in Mb/s as the switch states it, and of a port that is down
/// it states none.
pub fn ports(dump_reply: &str, config_reply: &str) -> Vec<PortStatus> {
    let dump = mca_dump(dump_reply);
    let config = system_cfg(config_reply);
    of_table(&dump, "interface")
        .filter_map(|r| {
            let port = text(r, "interface")?;
            let set = of_table(&config, "interface").find(|c| c["interface"] == port.as_str());
            let of = |key: &str| text(r, key).unwrap_or_default();
            Some(PortStatus {
                description: set.and_then(|c| text(c, "description")).unwrap_or_default(),
                status: if of("admin_status") == "down" {
                    "disabled"
                } else if of("oper_status") == "up" {
                    "connected"
                } else {
                    "notconnect"
                }
                .to_string(),
                // As a port list words it: `trunk`, or the one VLAN.
                vlan: match set.and_then(|c| text(c, "mode")).as_deref() {
                    Some("trunk") => "trunk".to_string(),
                    _ => set.and_then(|c| text(c, "native_vlan")).unwrap_or_default(),
                },
                duplex: of("duplex"),
                speed: of("speed"),
                media: of("media"),
                port,
            })
        })
        .collect()
}

/// Each configured port's mode and VLANs: an access port's one VLAN, or a
/// trunk's native VLAN and every VLAN it carries, the native one among
/// them.
pub fn port_vlans(config_reply: &str) -> Vec<PortVlans> {
    let config = system_cfg(config_reply);
    of_table(&config, "interface")
        .filter_map(|r| {
            let port = text(r, "interface")?;
            let carried = of_table(&config, "trunk")
                .find(|t| t["interface"] == port.as_str())
                .and_then(|t| text(t, "allowed_vlans"));
            Some(PortVlans {
                mode: text(r, "mode")?,
                vlan: text(r, "native_vlan").and_then(|v| v.parse().ok()),
                trunk_vlans: carried
                    .map(|list| crate::vlans::expand_vlan_list(&list))
                    .unwrap_or_default(),
                carries_none: false,
                port,
            })
        })
        .collect()
}

/// The VLANs the switch was given, each with the access ports in it. The
/// lines read give a VLAN its number and no name.
pub fn vlans(config_reply: &str) -> Vec<Vlan> {
    let config = system_cfg(config_reply);
    let modes = port_vlans(config_reply);
    of_table(&config, "vlan")
        .filter_map(|r| {
            let id: u16 = text(r, "vlan_id")?.parse().ok()?;
            Some(Vlan {
                id,
                name: String::new(),
                status: String::new(),
                ports: modes
                    .iter()
                    .filter(|p| p.mode == "access" && p.vlan == Some(id))
                    .map(|p| p.port.clone())
                    .collect(),
            })
        })
        .collect()
}

/// The switch's spanning tree from `mca-dump`: one tree for every VLAN,
/// the root's MAC, and each port's role, state and cost in the words a
/// spanning-tree listing prints. The switch is the root where the root's
/// MAC is its own, and its own priority is then the root's; of another
/// root it states only the MAC. A port that takes no part (its role is
/// `disabled`, as of every port with no link) is left out, as a listing
/// leaves it out. Which protocol runs is not in the reply.
///
/// Of the roles, the switch this was written against showed `designated`
/// and `disabled`, and of the states `forwarding` and `disabled`; the
/// others are read by the standard's words for them.
pub fn spanning_tree(dump_reply: &str) -> Vec<StpInstance> {
    let dump = mca_dump(dump_reply);
    let rows: Vec<&Value> = of_table(&dump, "stp").collect();
    let Some(first) = rows.first() else {
        return Vec::new();
    };
    let device = of_table(&dump, "device").next();
    let own = device.and_then(|d| text(d, "base_mac"));
    let root = text(first, "root_mac");
    let is_root = root.is_some() && root == own;
    let ports: Vec<StpPort> = rows
        .iter()
        .filter(|r| r["role"] != "disabled")
        .filter_map(|r| {
            Some(StpPort {
                port: text(r, "interface")?,
                role: crate::stp::role_as_printed(&text(r, "role")?),
                state: crate::stp::state_as_printed(&text(r, "state").unwrap_or_default()),
                cost: text(r, "cost").and_then(|c| c.parse().ok()),
            })
        })
        .collect();
    vec![StpInstance {
        instance: text(first, "instance").unwrap_or_default(),
        vlan: None,
        protocol: None,
        root_priority: is_root
            .then(|| text(first, "bridge_priority").and_then(|p| p.parse().ok()))
            .flatten(),
        is_root,
        root_port: ports
            .iter()
            .find(|p| p.role == "Root")
            .map(|p| p.port.clone()),
        root_bridge: root,
        bridge_address: own,
        ports,
    }]
}

/// The switch's gateway as `mca-dump` states it: its MAC and its address,
/// one more binding of the kind `swctrl mac show` gives. It is what says
/// that the address the switch sends everything else to and a neighbour
/// heard under the same MAC are one box.
pub fn gateway_binding(dump_reply: &str) -> Option<(String, Ipv4Addr)> {
    let start = dump_reply.find('{')?;
    let doc = serde_json::from_str::<Value>(dump_reply[start..].trim_end()).ok()?;
    let mac = crate::arp::normalise_mac(doc.get("gateway_mac")?.as_str()?)?;
    let ip = doc.get("gateway_ip")?.as_str()?.parse::<Ipv4Addr>().ok()?;
    (!ip.is_unspecified()).then_some((mac, ip))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The command, which the fixture below shares its name with.
    const DUMP_COMMAND: &str = super::DUMP;

    #[test]
    fn the_gateway_is_a_mac_and_an_address() {
        let dump = r#"{"gateway_ip": "192.0.2.1", "gateway_mac": "02:5E:00:10:00:01", "hostname": "LAB-USW"}"#;
        assert_eq!(
            gateway_binding(dump),
            Some(("025e00100001".to_string(), Ipv4Addr::new(192, 0, 2, 1)))
        );
        assert_eq!(gateway_binding(r#"{"gateway_ip": "192.0.2.1"}"#), None);
        assert_eq!(gateway_binding("-sh: mca-dump: not found"), None);
    }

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
        "service_mac": "02:5e:10:00:00:a9",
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
                         "service_mac": "02:5e:10:00:00:a9", "mgmt_ip": "10.40.0.12", "uptime": "1802068", "stp_root": "02:5e:10:00:00:a8",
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

    const CONFIG_REPLY: &str = "switch.vlan.1.id=1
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

    #[test]
    fn each_port_s_vlans_follow_the_vlan_default_unless_the_port_overrides_it() {
        assert_eq!(
            system_cfg(CONFIG_REPLY),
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

    /// The crawler's port list, VLANs and port modes are the rows above
    /// in its own shapes: state and speed from one reply, name and VLAN
    /// from the other.
    #[test]
    fn the_rows_fill_the_port_list_and_the_vlans_a_crawl_keeps() {
        let status =
            |port: &str, description: &str, status: &str, vlan: &str, speed: &str| PortStatus {
                port: port.into(),
                description: description.into(),
                status: status.into(),
                vlan: vlan.into(),
                duplex: if speed.is_empty() { "" } else { "full" }.into(),
                speed: speed.into(),
                media: "GE".into(),
            };
        assert_eq!(
            ports(DUMP, CONFIG_REPLY),
            vec![
                status("Port 1", "Lobby", "notconnect", "trunk", ""),
                // The configured lines name no port 8.
                status("Port 8", "", "connected", "", "1000"),
            ]
        );
        let shut = DUMP.replacen("\"enable\": true", "\"enable\": false", 1);
        assert_eq!(ports(&shut, "")[0].status, "disabled");
        assert_eq!(ports(&shut, "")[0].vlan, "");
        assert!(
            ports("-sh: mca-dump: not found", CONFIG_REPLY).is_empty(),
            "a port is listed where its state is known"
        );

        let mode = |port: &str, mode: &str, vlan: u16, carried: &[u16]| PortVlans {
            port: port.into(),
            mode: mode.into(),
            vlan: Some(vlan),
            trunk_vlans: carried.to_vec(),
            carries_none: false,
        };
        assert_eq!(
            port_vlans(CONFIG_REPLY),
            vec![
                mode("Port 1", "trunk", 40, &[1, 30, 40]),
                mode("Port 2", "trunk", 1, &[1, 30, 40]),
                mode("Port 3", "access", 1, &[]),
            ]
        );
        let vlan = |id: u16, ports: &[&str]| Vlan {
            id,
            name: String::new(),
            status: String::new(),
            ports: ports.iter().map(|p| p.to_string()).collect(),
        };
        assert_eq!(
            vlans(CONFIG_REPLY),
            vec![vlan(1, &["Port 3"]), vlan(30, &[]), vlan(40, &[])]
        );
        let refused = "grep: /tmp/system.cfg: No such file or directory";
        assert!(port_vlans(refused).is_empty() && vlans(refused).is_empty());
    }

    /// One tree: the root is the switch itself where the root's MAC is its
    /// own, and a port with no link is not in it. The second dump is the
    /// first with another bridge as root and the uplink facing it; `root`
    /// as a port's role is the standard's word, not one the capture held.
    #[test]
    fn the_spanning_tree_is_one_instance_without_the_ports_that_take_no_part() {
        let own = spanning_tree(DUMP);
        assert_eq!(
            own,
            vec![StpInstance {
                instance: "0".into(),
                vlan: None,
                protocol: None,
                root_bridge: Some("02:5e:10:00:00:a8".into()),
                root_priority: Some(32768),
                is_root: true,
                root_port: None,
                bridge_address: Some("02:5e:10:00:00:a8".into()),
                ports: vec![StpPort {
                    port: "Port 8".into(),
                    role: "Desg".into(),
                    state: "FWD".into(),
                    cost: Some(20000),
                }],
            }]
        );
        assert!(!own[0].ports.iter().any(StpPort::is_blocked));

        let behind = DUMP
            .replace(
                "\"root_switch\": \"02:5e:10:00:00:a8\"",
                "\"root_switch\": \"02:5e:40:00:00:43\"",
            )
            .replace("\"stp_role\": \"designated\"", "\"stp_role\": \"root\"");
        let other = &spanning_tree(&behind)[0];
        assert!(!other.is_root);
        assert_eq!(other.root_bridge.as_deref(), Some("02:5e:40:00:00:43"));
        assert_eq!(other.root_priority, None, "only its own is stated");
        assert_eq!(other.root_port.as_deref(), Some("Port 8"));
        assert!(spanning_tree("-sh: mca-dump: not found").is_empty());
    }

    /// A crawl asks a UniFi switch what a collection asks it, in the same
    /// words: each of its commands is one the catalog lists.
    #[test]
    fn every_command_a_crawl_sends_is_one_the_catalog_lists() {
        let catalog = include_str!("../../../resources/catalog/unifi.yaml");
        for command in [INFO, DUMP_COMMAND, LLDP, MACS, CONFIG] {
            assert!(
                catalog
                    .lines()
                    .any(|l| l.trim() == format!("cmd: {command}")),
                "`{command}` is not in the catalog"
            );
        }
    }

    const INFO_REPLY: &str = "
Model:       USW-Lite-8-PoE
Version:     7.6.11.17272
MAC Address: 02:5e:10:00:00:a8
IP Address:  10.40.0.12
Hostname:    ACC-SW-3
Uptime:      1802054 seconds
NTP:         Synchronized

Status:      Connected (http://unifi.example.net:8080/inform)
";

    const LLDP_REPLY: &str = "Port  Chassis ID           Remote Port ID     System Name
----- -------------------- ------------------ ------------------
   8  02:5E:40:00:00:48    internal2          EDGE-FW-1.corp.example.net
   4  02:5E:30:00:00:80    Gi0/1              CORE-SW-1.corp.example.net
   5  02:5E:50:00:02:68    02:5E:50:00:02:6A  AP-LOBBY
   2  02:5E:20:00:00:A2    02:5E:20:00:00:A0  AP-STORES
";

    #[test]
    fn a_switch_is_known_by_its_info_and_nothing_else_is() {
        assert!(is_switch_info(INFO_REPLY));
        assert!(is_switch_info(
            "Model:       US-8-60W\nMAC Address: 02:5e:10:00:00:01\nHostname:    SW"
        ));
        // An access point answers the same command.
        assert!(!is_switch_info(
            "Model:       UAP-AC-Pro-Gen2\nMAC Address: 02:5e:10:00:00:02\nHostname:    AP"
        ));
        // Junos prints a `Model:` and a `Hostname:` of its own.
        assert!(!is_switch_info("Hostname: USER-SW\nModel: ex4300-48t"));
        assert!(!is_switch_info("-sh: mca-cli-op: not found"));
        assert!(!is_switch_info(""));
    }

    #[test]
    fn the_two_replies_between_them_say_who_the_switch_is() {
        let id = identity(INFO_REPLY, DUMP);
        assert_eq!(
            id,
            Identity {
                hostname: Some("ACC-SW-3".into()),
                model: Some("USW-Lite-8-PoE".into()),
                version: Some("7.6.11.17272".into()),
                serial: Some("025E100000A8".into()),
                base_mac: Some("02:5e:10:00:00:a8".into()),
                service_mac: Some("02:5e:10:00:00:a9".into()),
                gateway: Some("10.40.0.1".into()),
                uptime_seconds: Some(1_802_054),
            }
        );
        // Either alone gives what it has.
        let alone = identity(INFO_REPLY, "-sh: mca-dump: not found");
        assert_eq!(alone.hostname.as_deref(), Some("ACC-SW-3"));
        assert_eq!(alone.serial, None);
        assert_eq!(identity("", DUMP).model.as_deref(), Some("USW-Lite-8-PoE"));
        assert_eq!(identity("", ""), Identity::default());
    }

    #[test]
    fn its_addresses_are_its_interfaces_or_the_one_it_states() {
        assert_eq!(
            addresses(INFO_REPLY, DUMP, "10.40.0.12"),
            vec![DeviceAddress {
                ip: "10.40.0.12".into(),
                interface: Some("eth0".into()),
                is_management: true,
            }]
        );
        assert_eq!(
            addresses(INFO_REPLY, "", "192.0.2.200"),
            vec![DeviceAddress::management("10.40.0.12")]
        );
        assert!(addresses("", "", "192.0.2.200").is_empty());
    }

    /// The name is in one reply and the address in the other. Read apart
    /// they were two neighbours on one port, one with no name and one with
    /// nowhere to go.
    #[test]
    fn a_neighbour_named_in_one_reply_and_addressed_in_the_other_is_one_neighbour() {
        let found = neighbours(DUMP, LLDP_REPLY);
        let seen: Vec<_> = found
            .iter()
            .map(|n| {
                (
                    n.local_interface.as_deref().unwrap(),
                    n.device_id.as_str(),
                    n.short_name.as_str(),
                    n.remote_interface.as_deref(),
                    n.address(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                // A port id that is a MAC gives way to the description.
                (
                    "Port 2",
                    "AP-STORES",
                    "AP-STORES",
                    Some("eth1"),
                    Some("10.40.0.21")
                ),
                // A port id that is a name is kept, whatever is typed on it.
                (
                    "Port 4",
                    "CORE-SW-1.corp.example.net",
                    "CORE-SW-1",
                    Some("Gi0/1"),
                    Some("10.40.0.7")
                ),
                (
                    "Port 8",
                    "EDGE-FW-1.corp.example.net",
                    "EDGE-FW-1",
                    Some("internal2"),
                    None
                ),
                // Only `swctrl` heard this one.
                (
                    "Port 5",
                    "AP-LOBBY",
                    "AP-LOBBY",
                    Some("02:5e:50:00:02:6a"),
                    None
                ),
            ]
        );
        assert_eq!(found[0].chassis_id.as_deref(), Some("02:5e:20:00:00:a2"));
        assert_eq!(
            found[0].peer_mac.as_deref(),
            Some("02:5e:20:00:00:a0"),
            "the port's MAC is the one a MAC table holds"
        );
        assert_eq!(found[1].peer_mac, None);
        assert!(found.iter().all(|n| n.discovered_by == Protocol::Lldp));

        // Either reply alone still gives its neighbours.
        let unnamed = neighbours(DUMP, "-sh: swctrl: not found");
        assert_eq!(unnamed.len(), 3);
        assert_eq!(unnamed[1].device_id, "02:5e:30:00:00:80");
        assert_eq!(unnamed[1].address(), Some("10.40.0.7"));
        let unaddressed = neighbours("", LLDP_REPLY);
        assert_eq!(unaddressed.len(), 4);
        assert_eq!(unaddressed[0].short_name, "EDGE-FW-1");
        assert!(neighbours("", "").is_empty());
    }

    #[test]
    fn the_mac_table_is_on_named_ports_and_a_mac_keeps_every_address_it_used() {
        let raw = "port vlan mac-address       ip-address      hostname          uptime     age wireless-type
---- ---- ----------------- --------------- ---------------- ------- ------- -------------
   3   14 02:5e:60:00:75:37 10.41.14.4                       832465     122
   2    1 02:5e:20:00:00:a0                                  1801965     136
   8    1 02:5e:40:00:00:48 10.40.0.1                        1801961     110
   8   14 02:5e:40:00:00:48 10.41.14.1                       1801961     116
Total number of entries: 4
";
        assert_eq!(
            mac_entries(raw),
            vec![
                MacEntry {
                    mac: "025e60007537".into(),
                    port: "Port 3".into(),
                    vlan: Some("14".into())
                },
                MacEntry {
                    mac: "025e200000a0".into(),
                    port: "Port 2".into(),
                    vlan: Some("1".into())
                },
                MacEntry {
                    mac: "025e40000048".into(),
                    port: "Port 8".into(),
                    vlan: Some("1".into())
                },
                MacEntry {
                    mac: "025e40000048".into(),
                    port: "Port 8".into(),
                    vlan: Some("14".into())
                },
            ]
        );
        assert_eq!(
            bindings(raw),
            vec![
                (
                    "025e60007537".to_string(),
                    vec![Ipv4Addr::new(10, 41, 14, 4)]
                ),
                (
                    "025e40000048".to_string(),
                    vec![Ipv4Addr::new(10, 40, 0, 1), Ipv4Addr::new(10, 41, 14, 1)]
                ),
            ]
        );
        assert!(mac_entries("-sh: swctrl: not found").is_empty());
        assert!(bindings("-sh: swctrl: not found").is_empty());
    }
}
