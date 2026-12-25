//! Huawei VRP and HPE Comware, which share the VRP command line.

use serde_json::{json, Map, Value};

/// `display stp`: one row per port and instance, with the bridge's own
/// identifier, the port's own identifier and the designated bridge and
/// port it hears, as `ios_stp_detail` gives them, so spanning tree names a
/// cable's far port with LLDP off.
///
/// Two layouts. Huawei VRP and Comware 5 print `CIST Bridge :32768.00e0-fc00-0001`
/// and, per port, `----[Port1(GigabitEthernet0/0/1)][FORWARDING]----`,
/// `Port Role :Root Port`, `Port Priority :128` and
/// `Designated Bridge/Port :4096.00e0-fc00-0002 / 128.1` (Comware 5 writes
/// `Desg. Bridge/Port`); the port's own identifier is its priority and the
/// number in its header. Comware 7 prints `Bridge ID : 32768.000f-e200-2200`,
/// `Port ID : 128.153` and `Desg.bridge/port : 32768.000f-e200-2200, 128.2`
/// (or `Desg. bridge/port`), per CIST, MSTI or, in PVST mode, VLAN.
///
/// Layouts from H3C's Comware 7 spanning-tree command reference (the
/// `display stp` examples in MSTP and PVST mode), a published HP 1910
/// (Comware 5) capture, and the field list of NOC's Huawei VRP
/// spanning-tree script (read for the layout only). Not met on a device
/// here.
pub fn display_stp(raw: &str) -> Vec<Value> {
    let mut rows = Vec::new();
    let mut instance = String::from("CIST");
    let mut bridge: Option<(String, String)> = None;
    let mut root: Option<String> = None;
    let mut port: Option<Map<String, Value>> = None;
    // The port's number in its header and its priority, for a layout that
    // prints no `Port ID`.
    let mut number: Option<String> = None;
    let mut priority: Option<String> = None;
    let flush = |port: &mut Option<Map<String, Value>>,
                 number: &mut Option<String>,
                 priority: &mut Option<String>,
                 rows: &mut Vec<Value>| {
        if let Some(mut p) = port.take() {
            if !p.contains_key("port_id") {
                if let (Some(n), Some(pr)) = (number.as_ref(), priority.as_ref()) {
                    p.insert("port_id".into(), json!(format!("{pr}.{n}")));
                }
            }
            rows.push(Value::Object(p));
        }
        *number = None;
        *priority = None;
    };
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        // `-------[CIST Global Info][Mode MSTP]-------`, `[MSTI 1 Global Info]`,
        // `[VLAN 10 Global Info]`.
        if let Some(i) = t.find(" Global Info]") {
            flush(&mut port, &mut number, &mut priority, &mut rows);
            instance = t[..i]
                .trim_start_matches('-')
                .trim_start_matches('[')
                .to_string();
            bridge = None;
            root = None;
            continue;
        }
        // `----[Port1(GigabitEthernet0/0/1)][FORWARDING]----`
        if let Some(rest) = t.trim_start_matches('-').strip_prefix("[Port") {
            let (Some(open), Some(close)) = (rest.find('('), rest.find(')')) else {
                continue;
            };
            if open >= close {
                continue;
            }
            flush(&mut port, &mut number, &mut priority, &mut rows);
            let state = rest[close..]
                .split_once('[')
                .and_then(|(_, s)| s.split_once(']'))
                .map(|(s, _)| s.trim().to_ascii_lowercase())
                .unwrap_or_default();
            let mut m = Map::new();
            m.insert("instance".into(), json!(instance));
            m.insert("interface".into(), json!(rest[open + 1..close].trim()));
            m.insert("state".into(), json!(state));
            if let Some((prio, mac)) = &bridge {
                m.insert("bridge_priority".into(), json!(prio));
                m.insert("bridge_mac".into(), json!(mac));
            }
            if let Some(r) = &root {
                m.insert("root_mac".into(), json!(r));
            }
            number = Some(rest[..open].trim().to_string());
            port = Some(m);
            continue;
        }
        let Some((k, v)) = t.split_once(':') else {
            continue;
        };
        let key: String = k
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '.')
            .collect::<String>()
            .to_ascii_lowercase();
        let v = v.trim();
        // `32768.000f-e200-2200`, maybe followed by `/ 0` or `, 0`.
        let id = |v: &str| -> Option<(String, String)> {
            let first = v.split(['/', ',']).next()?.trim();
            let (p, m) = first.split_once('.')?;
            Some((p.trim().to_string(), m.trim().to_string()))
        };
        match port.as_mut() {
            None => match key.as_str() {
                "cistbridge" | "bridgeid" | "mstibridgeid" => bridge = id(v),
                "cistroot/erpc" | "rootid/erpc" | "vlanrootid/rpc" => {
                    root = id(v).map(|(_, m)| m);
                }
                // An MSTI's root is its regional root.
                "mstiregroot/irpc" | "regrootid/irpc" if instance.starts_with("MSTI") => {
                    root = id(v).map(|(_, m)| m);
                }
                _ => {}
            },
            Some(p) => match key.as_str() {
                "portrole" => {
                    // `CIST Designated Port`, `Root Port`, `Alternate Port`,
                    // `Designated Port (Boundary)`.
                    let role = v
                        .split_whitespace()
                        .find(|w| !matches!(*w, "CIST" | "MSTI" | "Regional"))
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    p.insert("role".into(), json!(role));
                }
                "portpriority" => priority = Some(v.to_string()),
                "portid" => {
                    p.insert("port_id".into(), json!(v));
                }
                k if k.starts_with("portcost") => {
                    if let Some(a) = v.split("Active=").nth(1) {
                        p.insert(
                            "cost".into(),
                            json!(a.split([',', ' ', '/']).next().unwrap_or("").trim()),
                        );
                    }
                }
                "desgbridge/port" | "designatedbridge/port" => {
                    // `32768.000f-e200-2200 / 128.2` or `32768.000f-e200-2200, 128.2`
                    let mut parts = v.split(['/', ',']);
                    let b = parts.next().unwrap_or("").trim();
                    let dport = parts.next().unwrap_or("").trim();
                    if let Some((prio, mac)) = b.split_once('.') {
                        p.insert("designated_bridge_priority".into(), json!(prio.trim()));
                        p.insert("designated_bridge_mac".into(), json!(mac.trim()));
                    }
                    if !dport.is_empty() {
                        p.insert("designated_port_id".into(), json!(dport));
                    }
                }
                _ => {}
            },
        }
    }
    flush(&mut port, &mut number, &mut priority, &mut rows);
    rows
}

/// `display version` on Comware: `HPE Comware Software, Version 7.1.070,
/// Release 2612`, then `HPE 5940 48XGT 6QSFP+ Switch uptime is 0 weeks, 3
/// days, …`, whose head is the model without the maker's word. The release
/// and the model are found as the classic crawler finds them.
///
/// From HPE's and H3C's command references; not met on a device here.
pub fn comware_version(raw: &str) -> Vec<Value> {
    let mut m = Map::new();
    if let Some(v) = corelens_discover::release::release_in(raw) {
        m.insert("os_version".into(), json!(v));
    }
    if let Some(model) = corelens_discover::comware::model_of(raw) {
        m.insert("model".into(), json!(model));
    }
    let uptime = raw
        .lines()
        .find_map(|l| l.trim().split_once(" uptime is ").map(|(_, u)| u.trim()));
    if m.is_empty() {
        return Vec::new();
    }
    if let Some(u) = uptime.filter(|u| !u.is_empty()) {
        m.insert("uptime".into(), json!(u));
    }
    vec![Value::Object(m)]
}

/// Comware's `display device manuinfo`: the serial number of each slot, a
/// row for each, since the boards of a stack are one switch with several.
/// From H3C's command reference; not met on a device here.
pub fn comware_manuinfo(raw: &str) -> Vec<Value> {
    serials(corelens_discover::comware::serials_of(raw))
}

/// VRP's `display esn`, the same way. From Huawei's command reference; not
/// met on a device here.
pub fn huawei_esn(raw: &str) -> Vec<Value> {
    serials(corelens_discover::huawei::serials_of(raw))
}

fn serials(found: Vec<String>) -> Vec<Value> {
    found.into_iter().map(|s| json!({ "serial": s })).collect()
}

/// Whether a cell is an address, with its length after a slash where the
/// platform writes one: the address and the length.
fn address(cell: &str) -> Option<(&str, Option<&str>)> {
    let (ip, len) = match cell.split_once('/') {
        Some((ip, len)) => (ip, Some(len)),
        None => (cell, None),
    };
    ip.parse::<std::net::IpAddr>().ok()?;
    Some((ip, len.filter(|l| l.parse::<u8>().is_ok())))
}

/// `display ip interface brief`, on Huawei VRP and on Comware. The columns
/// are the same facts in another order, so the header says which is which:
/// VRP prints `Interface  IP Address/Mask  Physical  Protocol`, Comware
/// `Interface  Physical  Protocol  IP address  [VPN instance]
/// Description`. No cell of the columns read holds a space. An interface
/// with no address (`unassigned`, `--`) is a row without one. `*down` is
/// an interface somebody shut.
///
/// From Huawei's and H3C's command references; not met on a device here.
pub fn ip_interface_brief(raw: &str) -> Vec<Value> {
    let mut lines = raw.lines();
    let Some(header) = lines.by_ref().find(|l| {
        let l = l.trim().to_ascii_lowercase();
        l.starts_with("interface") && l.contains("physical") && l.contains("protocol")
    }) else {
        return Vec::new();
    };
    let header = header.to_ascii_lowercase();
    let address_first = header.find("ip address") < header.find("physical");
    let has_vpn = header.contains("vpn");
    let mut out = Vec::new();
    for line in lines {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 4 {
            continue;
        }
        let (ip, physical, protocol) = if address_first {
            (f[1], f[2], f[3])
        } else {
            (f[3], f[1], f[2])
        };
        let state = |s: &str| {
            s.trim_start_matches(['*', '^'])
                .split('(')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
        };
        let oper = state(protocol);
        if !matches!(oper.as_str(), "up" | "down") {
            continue;
        }
        let mut m = Map::new();
        m.insert("interface".into(), json!(f[0]));
        m.insert(
            "admin_status".into(),
            json!(if physical.starts_with('*') {
                "down"
            } else {
                "up"
            }),
        );
        m.insert("oper_status".into(), json!(oper));
        if let Some((ip, len)) = address(ip) {
            m.insert("ip_address".into(), json!(ip));
            if let Some(len) = len {
                m.insert("prefix_length".into(), json!(len));
            }
        }
        if has_vpn {
            if let Some(vpn) = f.get(4).filter(|v| **v != "--" && **v != "-") {
                m.insert("vrf".into(), json!(vpn));
            }
        }
        out.push(Value::Object(m));
    }
    out
}

/// Huawei VRP's `display arp`: `IP ADDRESS  MAC ADDRESS  EXPIRE(M)  TYPE
/// INTERFACE  VPN-INSTANCE`, and under an entry learned on a switch port a
/// line of its own with the VLAN (`100/-`). TYPE is `I -` for the switch's
/// own address, `D` and a slot number for a learned one, `S--` for one typed; the expiry
/// is printed for a learned one alone.
///
/// From Huawei's command reference; not met on a device here.
pub fn huawei_arp(raw: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for line in raw.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let Some(first) = f.first() else { continue };
        // The VLAN of the entry above.
        if line.starts_with(' ') && f.len() == 1 {
            if let (Some((vlan, _)), Some(Value::Object(m))) =
                (first.split_once('/'), out.last_mut())
            {
                if vlan.parse::<u16>().is_ok() {
                    m.insert("vlan".into(), json!(vlan));
                }
            }
            continue;
        }
        if first.parse::<std::net::Ipv4Addr>().is_err() || f.len() < 4 {
            continue;
        }
        if corelens_discover::arp::normalise_mac(f[1]).is_none() {
            // `Incomplete`: asked for and not answered.
            continue;
        }
        let mut rest = f[2..].iter().copied().peekable();
        let mut m = Map::new();
        m.insert("ip_address".into(), json!(first));
        m.insert("mac_address".into(), json!(f[1]));
        if let Some(age) = rest.next_if(|w| w.chars().all(|c| c.is_ascii_digit())) {
            m.insert("age".into(), json!(age));
        }
        let Some(kind) = rest.next() else { continue };
        rest.next_if(|w| *w == "-");
        m.insert(
            "type".into(),
            json!(match kind.chars().next() {
                Some('I') => "interface",
                Some('S') => "static",
                _ => "dynamic",
            }),
        );
        let Some(interface) = rest.next() else {
            continue;
        };
        m.insert("interface".into(), json!(interface));
        if let Some(vpn) = rest.next() {
            m.insert("vrf".into(), json!(vpn));
        }
        out.push(Value::Object(m));
    }
    out
}

/// `display ip routing-table` on Huawei VRP: `Destination/Mask  Proto  Pre
/// Cost  Flags  NextHop  Interface`, a further next hop of the route above
/// on a line without its destination. A `Direct` route is the device's own
/// and has no next hop but itself.
///
/// From Huawei's command reference; not met on a device here.
pub fn huawei_routing_table(raw: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut inside = false;
    for line in raw.lines() {
        let mut f: Vec<&str> = line.split_whitespace().collect();
        if f.first().is_some_and(|w| w.starts_with("Destination/Mask")) {
            inside = true;
            continue;
        }
        if !inside || f.is_empty() {
            continue;
        }
        let prefix = f[0].contains('/') && address(f[0]).is_some();
        let head = if prefix { f.remove(0) } else { "" };
        // Proto, Pre, Cost, then Flags where it has any, then the hop.
        let Some(at) = f.iter().position(|w| w.parse::<std::net::IpAddr>().is_ok()) else {
            continue;
        };
        let number = |i: usize| f.get(i).filter(|w| w.parse::<u32>().is_ok());
        if at < 3 || number(1).is_none() {
            continue;
        }
        let interface = f.get(at + 1).copied().unwrap_or("");
        if !prefix {
            // A leg of the route above.
            if let Some(Value::Object(m)) = out.last_mut() {
                for (key, leg) in [("next_hop", f[at]), ("interface", interface)] {
                    let had = m.get(key).and_then(Value::as_str).unwrap_or("");
                    if !had.is_empty() && !leg.is_empty() {
                        let both = format!("{had}, {leg}");
                        m.insert(key.into(), json!(both));
                    }
                }
            }
            continue;
        }
        let direct = f[0].eq_ignore_ascii_case("direct");
        let proto = f[0].to_ascii_lowercase();
        let mut m = Map::new();
        m.insert("prefix".into(), json!(head));
        m.insert(
            "protocol".into(),
            json!(match proto.as_str() {
                "direct" if f[at] == "127.0.0.1" => "local",
                "direct" => "connected",
                "o_ase" | "o_nssa" | "o_inter" => "ospf",
                "ibgp" | "ebgp" => "bgp",
                p if p.starts_with("isis") => "isis",
                p => p,
            }),
        );
        m.insert("ad".into(), json!(f[1]));
        if let Some(cost) = number(2) {
            m.insert("metric".into(), json!(cost));
        }
        if !direct {
            m.insert("next_hop".into(), json!(f[at]));
        }
        if !interface.is_empty() {
            m.insert("interface".into(), json!(interface));
        }
        out.push(Value::Object(m));
    }
    out
}

/// `display ospf peer`, in its two layouts. Huawei VRP prints a block for
/// each neighbour (`Area 0.0.0.0 interface 192.0.2.2(Vlanif100)'s
/// neighbors`, ` Router ID: …  Address: …`, `State: Full  Mode: …`);
/// Comware 7, and VRP's `brief`, a table under ` Area: 0.0.0.0` with
/// `Router ID  Address  Pri  Dead-Time  State  Interface`.
///
/// From Huawei's and H3C's command references; not met on a device here.
pub fn ospf_peer(raw: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut area = String::new();
    let mut interface = String::new();
    let mut table = false;
    for line in raw.lines() {
        let t = line.trim();
        let f: Vec<&str> = t.split_whitespace().collect();
        if let Some(rest) = t.strip_prefix("Area") {
            let rest = rest.trim_start_matches(':').trim();
            area = rest.split_whitespace().next().unwrap_or("").to_string();
            interface = rest
                .split_once('(')
                .and_then(|(_, r)| r.split_once(')'))
                .map(|(i, _)| i.to_string())
                .unwrap_or_default();
            table = false;
        } else if t.starts_with("Router ID") && t.contains("Dead-Time") {
            table = true;
        } else if let Some(rest) = t.strip_prefix("Router ID:") {
            let mut w = rest.split_whitespace();
            let id = w.next().unwrap_or("");
            let at = w.next().filter(|l| *l == "Address:").and(w.next());
            if id.parse::<std::net::Ipv4Addr>().is_ok() {
                let mut m = Map::new();
                m.insert("neighbor_id".into(), json!(id));
                if let Some(at) = at {
                    m.insert("neighbor_ip".into(), json!(at));
                }
                m.insert("area".into(), json!(area));
                if !interface.is_empty() {
                    m.insert("interface".into(), json!(interface));
                }
                out.push(Value::Object(m));
            }
        } else if let (Some(state), Some(Value::Object(m))) =
            (t.strip_prefix("State:"), out.last_mut())
        {
            if let Some(state) = state.split_whitespace().next() {
                m.insert("state".into(), json!(state));
            }
        } else if let (Some(up), Some(Value::Object(m))) =
            (t.strip_prefix("Neighbor is up for "), out.last_mut())
        {
            m.insert("uptime".into(), json!(up.trim()));
        } else if table
            && f.len() >= 6
            && f[..2]
                .iter()
                .all(|w| w.parse::<std::net::Ipv4Addr>().is_ok())
        {
            out.push(json!({
                "neighbor_id": f[0], "neighbor_ip": f[1], "priority": f[2],
                "state": f[4], "interface": f[5], "area": area,
            }));
        }
    }
    out
}

/// Huawei VRP's `display lldp neighbor`: a block for each port with a
/// neighbour (`XGigabitEthernet0/0/1 has 1 neighbor(s):`), then the
/// neighbour's own words, one label a line. A system description may run
/// over several lines; its first is kept.
///
/// From Huawei's command reference; not met on a device here.
pub fn huawei_lldp_neighbor(raw: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut port = String::new();
    for line in raw.lines() {
        let t = line.trim();
        if let Some((name, _)) = t
            .split_once(" has ")
            .filter(|(name, rest)| !name.contains(' ') && rest.contains("neighbor"))
        {
            port = name.to_string();
            continue;
        }
        let Some((key, value)) = t.split_once(':') else {
            continue;
        };
        let words = key.split_whitespace().collect::<Vec<_>>().join(" ");
        let value = value.trim();
        if words.eq_ignore_ascii_case("neighbor index") && !port.is_empty() {
            out.push(json!({"local_interface": port, "proto": "lldp"}));
            continue;
        }
        let field = match words.to_ascii_lowercase().as_str() {
            "chassis id" => "chassis_id",
            "port id" => "neighbor_interface",
            "port description" => "port_description",
            "system name" => "neighbor_name",
            "system description" => "platform",
            "system capabilities enabled" => "capabilities",
            "management address" | "management address value" => "mgmt_address",
            _ => continue,
        };
        if value.is_empty() || value == "--" {
            continue;
        }
        if let Some(Value::Object(m)) = out.last_mut() {
            m.entry(field).or_insert_with(|| json!(value));
        }
    }
    out
}

/// Comware's `display lldp neighbor-information verbose`: a block for each
/// neighbour under `LLDP neighbor-information of port 5[XGE1/0/5]:`.
/// ntc-templates' template passes over the system description and the
/// capabilities, which are what a neighbour nobody logs in to is known by.
/// The description runs over several lines, and the model may be on a line
/// of its own in it, so the lines are kept.
///
/// Read against ntc-templates' capture of the command.
pub fn comware_lldp_neighbor(raw: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut port = String::new();
    let mut describing = false;
    for line in raw.lines() {
        let t = line.trim();
        if let Some((_, rest)) = t
            .strip_prefix("LLDP neighbor-information of port ")
            .and_then(|r| r.split_once('['))
        {
            port = rest.split(']').next().unwrap_or("").to_string();
            describing = false;
            continue;
        }
        let label = t.split_once(':').map(|(key, value)| {
            let words = key.split_whitespace().collect::<Vec<_>>().join(" ");
            (words.to_ascii_lowercase(), value.trim())
        });
        let field = match label.as_ref().map(|(key, _)| key.as_str()) {
            Some("lldp neighbor index") => {
                if !port.is_empty() {
                    out.push(json!({"local_interface": port, "proto": "lldp"}));
                }
                describing = false;
                continue;
            }
            Some("chassis id") => "chassis_id",
            Some("port id") => "neighbor_interface",
            Some("port description") => "neighbor_interface_description",
            Some("system name") => "neighbor_name",
            Some("system description") => "system_description",
            Some("system capabilities enabled") => "capabilities",
            Some("management address") => "mgmt_address",
            Some("port vlan id(pvid)") => "vlan_id",
            _ => {
                // The description goes on until its next label, which is
                // the capabilities' in every reply.
                let ends = label
                    .as_ref()
                    .is_some_and(|(key, _)| key.starts_with("system capabilities"));
                describing &= !ends && !t.is_empty();
                if let Some(Value::String(said)) = out
                    .last_mut()
                    .filter(|_| describing)
                    .and_then(|m| m.get_mut("system_description"))
                {
                    said.push('\n');
                    said.push_str(t);
                }
                continue;
            }
        };
        let value = label.map_or("", |(_, value)| value);
        describing = field == "system_description";
        // Capabilities are named (`Bridge, Router`), never a number alone.
        let says = value.chars().any(|c| c.is_ascii_alphabetic()) || field != "capabilities";
        if value.is_empty() || value == "--" || !says {
            continue;
        }
        if let Some(Value::Object(m)) = out.last_mut() {
            m.entry(field).or_insert_with(|| json!(value));
        }
    }
    out
}

/// Comware's `display link-aggregation verbose`: each aggregate with its
/// members, as the classic crawler reads it.
pub fn comware_link_aggregation(raw: &str) -> Vec<Value> {
    corelens_discover::comware::parse_link_aggregation(raw)
        .into_iter()
        .map(|b| json!({"name": b.name, "protocol": b.protocol, "members": b.members.join(", ")}))
        .collect()
}

/// Comware 7's `display vlan brief`: `VLAN ID  Name  Port`, the ports three
/// or so to a line and the rest on the lines under it. A name may hold a
/// space (`VLAN 0001`), so the cells are read where their headings stand.
///
/// From H3C's command reference; not met on a device here.
pub fn comware_vlan_brief(raw: &str) -> Vec<Value> {
    let lines: Vec<&str> = raw.lines().collect();
    let Some((h, st)) = lines
        .iter()
        .enumerate()
        .find_map(|(i, l)| super::text::starts(l, &["VLAN ID", "Name", "Port"]).map(|st| (i, st)))
    else {
        return Vec::new();
    };
    let mut out: Vec<(String, String, Vec<String>)> = Vec::new();
    for line in &lines[h + 1..] {
        let c = super::text::cells(line, &st);
        if c[0].parse::<u16>().is_ok() {
            out.push((c[0].clone(), c[1].clone(), Vec::new()));
        } else if !c[0].is_empty() {
            continue;
        }
        if let Some((_, _, ports)) = out.last_mut() {
            ports.extend(c[2].split_whitespace().map(str::to_string));
        }
    }
    out.into_iter()
        .map(|(id, name, ports)| {
            let mut m = Map::new();
            m.insert("vlan_id".into(), json!(id));
            m.insert("name".into(), json!(name));
            if !ports.is_empty() {
                m.insert("ports".into(), json!(ports.join(", ")));
            }
            Value::Object(m)
        })
        .collect()
}

/// Huawei VRP's `display eth-trunk`: each trunk with its members, as the
/// classic crawler reads it.
pub fn huawei_eth_trunk(raw: &str) -> Vec<Value> {
    corelens_discover::huawei::parse_eth_trunk(raw)
        .into_iter()
        .map(|b| json!({"name": b.name, "protocol": b.protocol, "members": b.members.join(", ")}))
        .collect()
}

/// VRRP's groups: Huawei's `display vrrp brief` (`VRID  State  Interface
/// Type  Virtual IP`) and Comware's `display vrrp` (`Interface  VRID
/// State  Running Pri  Adver Timer  Auth Type  Virtual IP`), whose heading
/// runs over two lines. The virtual address is the last cell of both.
///
/// From Huawei's and H3C's command references; not met on a device here.
pub fn vrrp(raw: &str) -> Vec<Value> {
    const STATES: [&str; 5] = ["Master", "Backup", "Initialize", "Inactive", "Non-active"];
    raw.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 5 {
                return None;
            }
            let vip = f.last()?.parse::<std::net::IpAddr>().ok()?;
            let state = f.iter().position(|w| STATES.contains(w))?;
            let mut m = Map::new();
            m.insert("proto".into(), json!("vrrp"));
            if state == 1 {
                m.insert("group".into(), json!(f[0]));
                m.insert("interface".into(), json!(f[2]));
            } else {
                m.insert("interface".into(), json!(f[0]));
                m.insert("group".into(), json!(f[1]));
                m.insert("priority".into(), json!(f[state + 1]));
            }
            m.insert("state".into(), json!(f[state]));
            m.insert("virtual_ip".into(), json!(vip.to_string()));
            Some(Value::Object(m))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col<'a>(r: &'a Value, k: &str) -> &'a str {
        r.get(k).and_then(Value::as_str).unwrap_or("")
    }

    /// Comware 7, MSTP, in the layout of H3C's command reference; the
    /// values invented. The port's own identifier is its `Port ID`, which
    /// need not match the number in its header.
    /// ntc-templates' capture: what its template reads, and what each
    /// neighbour says it is.
    #[test]
    fn a_comware_neighbour_says_what_it_is() {
        let rows = comware_lldp_neighbor(include_str!(
            "../../../../resources/templates/tests/hp_comware/display_lldp_neighbor-information_verbose/hp_comware_display_lldp_neighbor-information_verbose.raw"
        ));
        assert_eq!(rows.len(), 4, "{rows:#?}");
        assert_eq!(rows[0]["local_interface"], "Ten-GigabitEthernet1/0/0/1");
        assert_eq!(rows[0]["neighbor_interface"], "GigabitEthernet0/0/1");
        assert_eq!(rows[0]["neighbor_interface_description"], "TO_CORE_1");
        assert_eq!(rows[0]["neighbor_name"], "SW1");
        assert_eq!(rows[0]["chassis_id"], "70f9-6d6b-1234");
        assert_eq!(rows[0].get("mgmt_address"), None);
        assert_eq!(rows[1]["mgmt_address"], "10.6.5.4");
        assert_eq!(rows[1]["vlan_id"], "10");
        assert_eq!(rows[1]["capabilities"], "Bridge, Router, Customer Bridge");
        let said = rows[1]["system_description"].as_str().unwrap();
        assert!(said.ends_with("rights reserved."), "{said}");
        assert_eq!(
            corelens_discover::model::model_named(said).as_deref(),
            Some("S12510-X")
        );
    }

    #[test]
    fn a_comware_7_port_names_its_designated_bridge_and_port() {
        let raw = "<SW> display stp
-------[CIST Global Info][Mode MSTP]-------
 Bridge ID           : 32768.0200-0a62-0002
 Bridge times        : Hello 2s MaxAge 20s FwdDelay 15s MaxHops 20
 Root ID/ERPC        : 4096.0200-0a62-0001, 20
 RegRoot ID/IRPC     : 32768.0200-0a62-0002, 0
 RootPort ID         : 128.49
 BPDU-Protection     : Disabled

 ----[Port1(GigabitEthernet1/0/1)][FORWARDING]----
 Port protocol       : Enabled
 Port role           : Designated Port (Boundary)
 Port ID             : 128.1
 Port cost(Legacy)   : Config=auto, Active=20
 Desg.bridge/port    : 32768.0200-0a62-0002, 128.1
 Port edged          : Config=enabled, Active=enabled

 ----[Port49(Ten-GigabitEthernet1/0/49)][FORWARDING]----
 Port protocol       : Enabled
 Port role           : Root Port
 Port ID             : 128.49
 Port cost(Legacy)   : Config=auto, Active=2
 Desg. bridge/port   : 4096.0200-0a62-0001, 128.153
 Port edged          : Config=disabled, Active=disabled

-------[MSTI 1 Global Info]-------
 Bridge ID           : 32768.0200-0a62-0002
 RegRoot ID/IRPC     : 32768.0200-0a62-0002, 0
 ----[Port50(Ten-GigabitEthernet1/0/50)][DISCARDING]----
 Port role           : Alternate Port
 Port ID             : 128.50
 Port cost(Legacy)   : Config=auto, Active=2
 Desg.bridge/port    : 4096.0200-0a62-0001, 128.154
";
        let rows = display_stp(raw);
        assert_eq!(rows.len(), 3, "{rows:#?}");
        let up = &rows[1];
        assert_eq!(col(up, "instance"), "CIST");
        assert_eq!(col(up, "interface"), "Ten-GigabitEthernet1/0/49");
        assert_eq!(col(up, "role"), "root");
        assert_eq!(col(up, "state"), "forwarding");
        assert_eq!(col(up, "bridge_mac"), "0200-0a62-0002");
        assert_eq!(col(up, "root_mac"), "0200-0a62-0001");
        assert_eq!(col(up, "port_id"), "128.49");
        assert_eq!(col(up, "cost"), "2");
        assert_eq!(col(up, "designated_bridge_priority"), "4096");
        assert_eq!(col(up, "designated_bridge_mac"), "0200-0a62-0001");
        assert_eq!(col(up, "designated_port_id"), "128.153");
        assert_eq!(col(&rows[0], "role"), "designated");
        let alt = &rows[2];
        assert_eq!(col(alt, "instance"), "MSTI 1");
        assert_eq!(col(alt, "role"), "alternate");
        assert_eq!(col(alt, "state"), "discarding");
        assert_eq!(col(alt, "designated_port_id"), "128.154");
        let n = crate::tables::normalise("stp", up);
        assert_eq!(n.columns["interface"], "Ten-GigabitEthernet1/0/49");
        assert_eq!(n.columns["role"], "root");
    }

    /// Huawei VRP, and Comware 5 with `Desg. Bridge/Port`: no `Port ID`
    /// line, so the port's identifier is its priority and its header's
    /// number. Values invented, in the layout of a published HP 1910
    /// capture and of Huawei's `display stp`.
    #[test]
    fn a_vrp_port_s_identifier_is_its_priority_and_number() {
        let raw = "<HW> display stp
-------[CIST Global Info][Mode MSTP]-------
CIST Bridge         :32768.0200-0a62-0003
Config Times        :Hello 2s MaxAge 20s FwDly 15s MaxHop 20
CIST Root/ERPC      :4096.0200-0a62-0001 / 20
CIST RegRoot/IRPC   :32768.0200-0a62-0003 / 0
CIST RootPortId     :128.1
----[Port1(XGigabitEthernet0/0/1)][FORWARDING]----
 Port Protocol       :Enabled
 Port Role           :Root Port
 Port Priority       :128
 Port Cost(Dot1T )   :Config=auto / Active=2000
 Designated Bridge/Port   :4096.0200-0a62-0001 / 128.3
 Port Edged          :Config=default / Active=disabled
----[Port2(XGigabitEthernet0/0/2)][FORWARDING]----
 Port Protocol       :Enabled
 Port Role           :Designated Port
 Port Priority       :128
 Port Cost(Dot1T )   :Config=auto / Active=2000
 Designated Bridge/Port   :32768.0200-0a62-0003 / 128.2
";
        let rows = display_stp(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(col(&rows[0], "interface"), "XGigabitEthernet0/0/1");
        assert_eq!(col(&rows[0], "role"), "root");
        assert_eq!(col(&rows[0], "port_id"), "128.1");
        assert_eq!(col(&rows[0], "bridge_mac"), "0200-0a62-0003");
        assert_eq!(col(&rows[0], "root_mac"), "0200-0a62-0001");
        assert_eq!(col(&rows[0], "cost"), "2000");
        assert_eq!(col(&rows[0], "designated_bridge_mac"), "0200-0a62-0001");
        assert_eq!(col(&rows[0], "designated_port_id"), "128.3");
        assert_eq!(col(&rows[1], "port_id"), "128.2");
        assert_eq!(col(&rows[1], "role"), "designated");

        let comware5 = "-------[CIST Global Info][Mode RSTP]-------
CIST Bridge         :32768.0200-0a62-0004
CIST Root/ERPC      :32768.0200-0a62-0004 / 0
----[Port3(GigabitEthernet1/0/3)][FORWARDING]----
 Port Protocol       :enabled
 Port Role           :CIST Designated Port
 Port Priority       :128
 Port Cost(Legacy)   :Config=auto / Active=20
 Desg. Bridge/Port   :32768.0200-0a62-0004 / 128.3
";
        let rows = display_stp(comware5);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(col(&rows[0], "role"), "designated");
        assert_eq!(col(&rows[0], "port_id"), "128.3");
        assert_eq!(col(&rows[0], "designated_port_id"), "128.3");
        assert!(display_stp("Protocol Status     :Disabled\n").is_empty());
    }

    /// Comware 7's version text in the layout of HPE's documentation: the
    /// model from the line of its uptime, never the maker's name alone.
    #[test]
    fn a_comware_switch_names_its_model_and_release() {
        let rows = comware_version("HPE Comware Software, Version 7.1.070, Release 2612\nCopyright (c) 2010-2024 Hewlett Packard Enterprise Development LP\nHPE 5940 48XGT 6QSFP+ Switch uptime is 0 weeks, 3 days, 4 hours, 12 minutes\n");
        assert_eq!(
            rows,
            vec![
                json!({"os_version": "7.1.070 Release 2612", "model": "5940 48XGT 6QSFP+", "uptime": "0 weeks, 3 days, 4 hours, 12 minutes"})
            ]
        );
        assert!(comware_version("").is_empty());
    }

    /// The same table from the two platforms, each with its own order of
    /// columns; an interface with no address is still an interface.
    #[test]
    fn an_interface_s_address_is_read_in_either_order_of_columns() {
        let vrp = ip_interface_brief("*down: administratively down\n(s): spoofing\nThe number of interface that is UP in Physical is 2\n\nInterface                         IP Address/Mask      Physical   Protocol\nMEth0/0/1                         unassigned           *down      down\nNULL0                             unassigned           up         up(s)\nVlanif10                          192.0.2.1/24         up         up\n");
        assert_eq!(vrp.len(), 3, "{vrp:#?}");
        assert_eq!(
            vrp[2],
            json!({"interface": "Vlanif10", "admin_status": "up", "oper_status": "up", "ip_address": "192.0.2.1", "prefix_length": "24"})
        );
        assert_eq!(vrp[0]["admin_status"], "down");
        assert!(vrp[0].get("ip_address").is_none());
        assert_eq!(vrp[1]["oper_status"], "up");
        let comware = ip_interface_brief("*down: administratively down\n(s): spoofing  (l): loopback\nInterface                Physical Protocol IP address      VPN instance Description\nM-GE0/0/0                down     down     --              --           --\nVlan10                   up       up       192.0.2.1       CUST-A       STAFF\n");
        assert_eq!(
            comware[1],
            json!({"interface": "Vlan10", "admin_status": "up", "oper_status": "up", "ip_address": "192.0.2.1", "vrf": "CUST-A"})
        );
        assert!(comware[0].get("vrf").is_none());
        let older = ip_interface_brief("Interface           Physical Protocol IP Address      Description\nGE1/0/1             up       up       192.0.2.9        Uplink to core\n");
        assert_eq!(older[0]["ip_address"], "192.0.2.9");
        assert!(older[0].get("vrf").is_none(), "{older:?}");
    }

    #[test]
    fn a_vrp_arp_entry_has_its_port_and_the_vlan_under_it() {
        let rows = huawei_arp("IP ADDRESS      MAC ADDRESS     EXPIRE(M) TYPE        INTERFACE   VPN-INSTANCE\n                                          VLAN/CEVLAN PVC\n------------------------------------------------------------------------------\n192.0.2.3       0200-5e00-0003            I -         Vlanif99\n192.0.2.1       0200-5e00-0001  18        D\x2d0         XGE0/0/1\n                                          99/-\n192.0.2.8       Incomplete      1         D\x2d0         XGE0/0/1\n                                          99/-\n192.0.2.7       0200-5e00-0007            S--         XGE0/0/2    CUST-A\n------------------------------------------------------------------------------\nTotal:4         Dynamic:2       Static:1     Interface:1\n");
        assert_eq!(rows.len(), 3, "{rows:#?}");
        assert_eq!(rows[0]["interface"], "Vlanif99");
        assert_eq!(
            rows[1],
            json!({"ip_address": "192.0.2.1", "mac_address": "0200-5e00-0001", "age": "18", "type": "dynamic", "interface": "XGE0/0/1", "vlan": "99"})
        );
        assert_eq!(rows[2]["vrf"], "CUST-A");
    }

    #[test]
    fn a_vrp_route_has_its_legs_and_a_direct_one_no_next_hop() {
        let rows = huawei_routing_table("Route Flags: R - relay, D - download to fib\n------------------------------------------------------------------------------\nRouting Tables: Public\n         Destinations : 4        Routes : 5\n\nDestination/Mask    Proto   Pre  Cost      Flags NextHop         Interface\n\n        0.0.0.0/0   Static  60   0          RD   192.0.2.254     Vlanif200\n  198.51.100.0/24   OSPF    10   2           D   192.0.2.1       Vlanif100\n                    OSPF    10   2           D   192.0.2.5       Vlanif101\n     192.0.2.0/30   Direct  0    0           D   192.0.2.2       Vlanif100\n     192.0.2.2/32   Direct  0    0           D   127.0.0.1       Vlanif100\n");
        assert_eq!(rows.len(), 4, "{rows:#?}");
        assert_eq!(
            rows[0],
            json!({"prefix": "0.0.0.0/0", "protocol": "static", "ad": "60", "metric": "0", "next_hop": "192.0.2.254", "interface": "Vlanif200"})
        );
        assert_eq!(rows[1]["next_hop"], "192.0.2.1, 192.0.2.5");
        assert_eq!(rows[1]["interface"], "Vlanif100, Vlanif101");
        assert_eq!(
            rows[2],
            json!({"prefix": "192.0.2.0/30", "protocol": "connected", "ad": "0", "metric": "0", "interface": "Vlanif100"})
        );
        assert_eq!(rows[3]["protocol"], "local");
    }

    #[test]
    fn an_ospf_peer_is_read_from_the_block_and_from_the_table() {
        let block = ospf_peer("\n\t OSPF Process 1 with Router ID 198.51.100.3\n\t\t Neighbors \n\n Area 0.0.0.0 interface 192.0.2.2(Vlanif100)'s neighbors\n Router ID: 198.51.100.1      Address: 192.0.2.1\n   State: Full  Mode:Nbr is  Slave  Priority: 1\n   DR: 192.0.2.1  BDR: 192.0.2.2  MTU: 0\n   Neighbor is up for 76:20:13\n");
        assert_eq!(
            block,
            vec![
                json!({"neighbor_id": "198.51.100.1", "neighbor_ip": "192.0.2.1", "area": "0.0.0.0", "interface": "Vlanif100", "state": "Full", "uptime": "76:20:13"})
            ]
        );
        let table = ospf_peer("\n         OSPF Process 1 with Router ID 198.51.100.1\n               Neighbor Brief Information\n\n Area: 0.0.0.0\n Router ID       Address         Pri Dead-Time  State             Interface\n 198.51.100.3    192.0.2.2       1   37         Full/BDR          Vlan100\n");
        assert_eq!(
            table,
            vec![
                json!({"neighbor_id": "198.51.100.3", "neighbor_ip": "192.0.2.2", "priority": "1", "state": "Full/BDR", "interface": "Vlan100", "area": "0.0.0.0"})
            ]
        );
    }

    #[test]
    fn a_vrp_lldp_neighbour_is_a_row_with_its_port_name_and_address() {
        let rows = huawei_lldp_neighbor("XGigabitEthernet0/0/1 has 1 neighbor(s):\n\nNeighbor index :1\nChassis type   :MAC address\nChassis ID     :0200-5e00-0001\nPort ID type   :Interface name\nPort ID        :Ten-GigabitEthernet1/0/3\nPort description    :to agg\nSystem name         :core-one\nSystem description  :Example Platform Software\n A second line: of it\nSystem capabilities supported   :bridge router\nSystem capabilities enabled     :bridge router\nManagement address type  :ipv4\nManagement address value :192.0.2.1\nExpired time   :104s\n\nXGigabitEthernet0/0/2 has 0 neighbor(s)\n");
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(
            rows[0],
            json!({"local_interface": "XGigabitEthernet0/0/1", "proto": "lldp", "chassis_id": "0200-5e00-0001", "neighbor_interface": "Ten-GigabitEthernet1/0/3", "port_description": "to agg", "neighbor_name": "core-one", "platform": "Example Platform Software", "capabilities": "bridge router", "mgmt_address": "192.0.2.1"})
        );
    }

    #[test]
    fn a_comware_vlan_has_its_name_and_every_port_under_it() {
        let rows = comware_vlan_brief("Brief information about all VLANs:\nSupported Minimum VLAN ID: 1\nSupported Maximum VLAN ID: 4094\nDefault VLAN ID: 1\nVLAN ID   Name                             Port\n1         VLAN 0001                        GE1/0/1  GE1/0/2  GE1/0/3\n                                           GE1/0/4\n10        STAFF                            XGE1/0/49\n99        MGMT\n");
        assert_eq!(
            rows,
            vec![
                json!({"vlan_id": "1", "name": "VLAN 0001", "ports": "GE1/0/1, GE1/0/2, GE1/0/3, GE1/0/4"}),
                json!({"vlan_id": "10", "name": "STAFF", "ports": "XGE1/0/49"}),
                json!({"vlan_id": "99", "name": "MGMT"}),
            ]
        );
    }

    #[test]
    fn a_vrrp_group_is_read_from_either_platform_s_table() {
        let vrp = vrrp("Total:1     Master:1     Backup:0     Non-active:0\nVRID  State        Interface                Type     Virtual IP\n----------------------------------------------------------------\n1     Master       Vlanif10                 Normal   192.0.2.1\n");
        assert_eq!(
            vrp,
            vec![
                json!({"proto": "vrrp", "group": "1", "interface": "Vlanif10", "state": "Master", "virtual_ip": "192.0.2.1"})
            ]
        );
        let comware = vrrp("IPv4 Virtual Router Information:\n Running mode : Standard\n Total number of virtual routers : 1\n Interface          VRID  State        Running Adver   Auth     Virtual\n                                       Pri     Timer   Type     IP\n ---------------------------------------------------------------------\n Vlan10             1     Backup       100     100     None     192.0.2.1\n");
        assert_eq!(
            comware,
            vec![
                json!({"proto": "vrrp", "interface": "Vlan10", "group": "1", "priority": "100", "state": "Backup", "virtual_ip": "192.0.2.1"})
            ]
        );
    }
}
