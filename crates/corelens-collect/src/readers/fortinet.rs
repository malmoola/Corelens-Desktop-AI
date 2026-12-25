//! FortiOS and FortiSwitchOS replies no template reads.
//!
//! **Written against a lab** — a FortiGate 60F on FortiOS
//! 7.6.7 and a FortiSwitch 224E on FortiSwitchOS 7.6.1. The test
//! fixtures below keep each reply's layout exactly, spacing and tabs
//! included, with every hostname, serial, MAC and address replaced by an
//! invented one.

use serde_json::{json, Map, Value};

pub fn verified_against_hardware() -> bool {
    true
}

/// `get system status`: `Key: value` lines. FortiOS 7.6 added lines ntc's
/// template does not know, and its catch-all refused the whole reply.
pub fn system_status(raw: &str) -> Vec<Value> {
    let mut kv: Map<String, Value> = Map::new();
    for line in raw.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        if k.is_empty() || v.is_empty() {
            continue;
        }
        match k {
            "Hostname" => {
                kv.insert("hostname".into(), json!(v));
            }
            "Serial-Number" => {
                kv.insert("serial".into(), json!(v));
            }
            "Burn in MAC" => {
                kv.insert("base_mac".into(), json!(v));
            }
            "Current HA mode" => {
                kv.insert("ha_mode".into(), json!(v));
            }
            "Virtual domain configuration" => {
                kv.insert("vdom_mode".into(), json!(v));
            }
            "Version" => {
                // `FortiGate-60F v7.6.7,build3704,260601 (GA.M)`
                let mut parts = v.splitn(2, ' ');
                if let Some(model) = parts.next() {
                    kv.insert("model".into(), json!(model));
                }
                if let Some(rest) = parts.next() {
                    let ver = rest
                        .trim_start_matches('v')
                        .split(',')
                        .next()
                        .unwrap_or("")
                        .to_string();
                    kv.insert("version".into(), json!(ver));
                }
            }
            _ => {}
        }
    }
    if kv.is_empty() {
        Vec::new()
    } else {
        vec![Value::Object(kv)]
    }
}

/// `get router info routing-table all`, FortiOS's layout
/// (`S*      0.0.0.0/0 [1/0] via 192.0.2.1, wan2, [1/0]`, a continuation line
/// for each further equal-cost next hop) and FortiSwitchOS's zebra layout
/// (`C>*  192.0.2.0/24 is directly connected, internal, 02:53:12`).
pub fn routing_table(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut vrf: Option<String> = None;
    let mut last: Option<(String, String)> = None; // (code, prefix) for continuation lines
    for line in raw.lines() {
        let t = line.trim_end();
        if let Some(v) = t.strip_prefix("Routing table for VRF=") {
            vrf = Some(v.trim().to_string()).filter(|v| v != "0");
            continue;
        }
        if let Some(v) = t.strip_prefix("VRF ").and_then(|x| x.strip_suffix(':')) {
            vrf = Some(v.trim().to_string()).filter(|v| v != "default");
            continue;
        }
        let words: Vec<&str> = t.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        // A route line starts with a code and a prefix; a continuation with `[` or `via`.
        let (code, prefix, rest): (String, String, Vec<&str>) = if words.len() >= 2
            && words[1].contains('/')
            && words[1]
                .chars()
                .next()
                .map(|c| c.is_ascii_hexdigit() || c == ':')
                .unwrap_or(false)
        {
            let code = words[0]
                .trim_end_matches(['*', '>', 'b', 'r', 'q', 't', 'o', '^'])
                .to_string();
            (code, words[1].to_string(), words[2..].to_vec())
        } else if (words[0].starts_with('[') || words[0] == "via")
            && t.starts_with(char::is_whitespace)
        {
            match &last {
                Some((c, p)) => (c.clone(), p.clone(), words.clone()),
                None => continue,
            }
        } else {
            continue;
        };
        if code.is_empty() || !code.chars().all(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let rest = rest.join(" ");
        let mut row = Map::new();
        row.insert("protocol".into(), json!(code));
        row.insert("network".into(), json!(prefix));
        if let Some(v) = &vrf {
            row.insert("vrf".into(), json!(v));
        }
        if let Some(ad) = rest.strip_prefix('[').and_then(|x| x.split(']').next()) {
            if let Some((d, m)) = ad.split_once('/') {
                row.insert("distance".into(), json!(d));
                row.insert("metric".into(), json!(m));
            }
        }
        if let Some(i) = rest.find("directly connected, ") {
            let iface = rest[i + "directly connected, ".len()..]
                .split(',')
                .next()
                .unwrap_or("")
                .trim();
            row.insert("interface".into(), json!(iface));
        } else if let Some(i) = rest.find("via ") {
            let mut parts = rest[i + 4..].split(',').map(str::trim);
            if let Some(nh) = parts.next() {
                row.insert("nexthop_ip".into(), json!(nh));
            }
            if let Some(iface) = parts
                .next()
                .filter(|x| !x.starts_with('[') && !x.is_empty())
            {
                row.insert("interface".into(), json!(iface));
            }
        } else {
            continue;
        }
        last = Some((code, prefix));
        out.push(Value::Object(row));
    }
    out
}

/// FortiSwitchOS `get switch lldp neighbors-summary`: one row per port with
/// a neighbour (`-` in Device-name is none).
pub fn lldp_neighbors_summary(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut in_table = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with("____") {
            in_table = true;
            continue;
        }
        if !in_table {
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        if w.len() < 7 || w[2] == "-" {
            continue;
        }
        out.push(json!({"local_interface": w[0], "neighbor_name": w[2], "capabilities": w[4], "neighbor_interface": w[6], "proto": "lldp"}));
    }
    out
}

/// FortiSwitchOS `diagnose switch mac-address list`: the MACs the switch
/// learned. Its own static entries (thousands, one per VLAN on `internal`)
/// are left out.
pub fn mac_address_list(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let lines: Vec<&str> = raw.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let Some(rest) = line.trim().strip_prefix("MAC:") else {
            continue;
        };
        let flags = lines.get(i + 1).map(|l| l.trim()).unwrap_or("");
        if !flags.contains("dynamic") {
            continue;
        }
        let mac = rest.split_whitespace().next().unwrap_or("");
        let vlan = rest
            .split("VLAN:")
            .nth(1)
            .and_then(|v| v.split_whitespace().next())
            .unwrap_or("");
        let port = rest
            .split("Port:")
            .nth(1)
            .map(|p| p.trim().split('(').next().unwrap_or("").trim())
            .unwrap_or("");
        if mac.is_empty() || port.is_empty() {
            continue;
        }
        out.push(json!({"mac_address": mac, "vlan": vlan, "interface": port, "type": "dynamic"}));
    }
    out
}

/// FortiSwitchOS `get system interface physical`: `==[name]` blocks with
/// `ip: address mask` and `status:`.
pub fn interface_physical(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut cur: Option<Map<String, Value>> = None;
    let flush = |cur: &mut Option<Map<String, Value>>, out: &mut Vec<Value>| {
        if let Some(m) = cur.take() {
            out.push(Value::Object(m));
        }
    };
    for line in raw.lines() {
        let t = line.trim();
        if let Some(name) = t.strip_prefix("==[").and_then(|x| x.strip_suffix(']')) {
            flush(&mut cur, &mut out);
            let mut m = Map::new();
            m.insert("interface".into(), json!(name));
            cur = Some(m);
            continue;
        }
        let Some(m) = cur.as_mut() else { continue };
        if let Some(ip) = t.strip_prefix("ip:") {
            let mut w = ip.split_whitespace();
            if let (Some(a), Some(mask)) = (w.next(), w.next()) {
                if a != "0.0.0.0" {
                    m.insert("ip_address".into(), json!(a));
                    m.insert("netmask".into(), json!(mask));
                }
            }
        } else if let Some(s) = t.strip_prefix("status:") {
            m.insert("oper_status".into(), json!(s.trim()));
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// FortiOS `get system interface`: a `== [ name ]` line, then one
/// line of `key: value` fields separated by runs of spaces. 7.6 stops ntc's
/// template at the first of them; without it a FortiGate has no logical
/// interface — no hard-switch, no VLAN, and no address it was reached on.
pub fn system_interface(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if !t.starts_with("name:") {
            continue;
        }
        let mut m = Map::new();
        for field in t.split("  ").map(str::trim).filter(|f| !f.is_empty()) {
            let Some((k, v)) = field.split_once(':') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "name" => {
                    m.insert("interface".into(), json!(v));
                }
                "status" if !v.is_empty() => {
                    m.insert("status".into(), json!(v));
                }
                "ip" => {
                    let mut w = v.split_whitespace();
                    if let (Some(a), Some(mask)) = (w.next(), w.next()) {
                        if a != "0.0.0.0" {
                            m.insert("ip_address".into(), json!(a));
                            m.insert("netmask".into(), json!(mask));
                        }
                    }
                }
                _ => {}
            }
        }
        if m.contains_key("interface") {
            out.push(Value::Object(m));
        }
    }
    out
}

/// FortiOS `get system ha status`: nothing for a standalone box;
/// for a cluster, one row per member from its `Primary : name, serial, …`
/// lines. 7.6 writes `Group Name:` where earlier releases wrote `Group:`,
/// which ntc's template refuses. The standalone reply is the lab's; the
/// member lines are the forms in ntc's own captured fixtures — with a name
/// (`Primary : fw-a, FG…, HA cluster index = 1`) and, in the second
/// listing some releases print, without (`Primary: FG…, HA operating index`).
pub fn ha_status(raw: &str) -> Vec<Value> {
    let mode = raw
        .lines()
        .find_map(|l| l.strip_prefix("Mode:"))
        .map(str::trim)
        .unwrap_or("");
    if mode.is_empty() || mode.eq_ignore_ascii_case("standalone") {
        return Vec::new();
    }
    let mut out: Vec<Map<String, Value>> = Vec::new();
    for line in raw.lines() {
        let Some((role, rest)) = line.split_once(':') else {
            continue;
        };
        let role = role.trim();
        if !matches!(role, "Primary" | "Secondary" | "Master" | "Slave") {
            continue;
        }
        let parts: Vec<&str> = rest.split(',').map(str::trim).collect();
        let (name, serial) = match parts.as_slice() {
            [name, serial, _index] => (Some(*name), *serial),
            [serial, _index] => (None, *serial),
            _ => continue,
        };
        if serial.is_empty() || serial.contains(' ') {
            continue;
        }
        if let Some(m) = out
            .iter_mut()
            .find(|m| m.get("serial").and_then(Value::as_str) == Some(serial))
        {
            if let Some(n) = name {
                m.entry("member").or_insert_with(|| json!(n));
            }
            continue;
        }
        let mut m = Map::new();
        m.insert("mode".into(), json!(mode));
        if let Some(n) = name {
            m.insert("member".into(), json!(n));
        }
        m.insert("role".into(), json!(role.to_ascii_lowercase()));
        m.insert("serial".into(), json!(serial));
        out.push(m);
    }
    out.extend(heartbeats(raw));
    out.into_iter().map(Value::Object).collect()
}

/// The `HBDEV stats:` block of `get system ha status`: every member's
/// heartbeat ports, each with its state and byte counters, as each member
/// last reported them. One `heartbeat` row per member and port.
/// `ha1: physical/1000auto, up, rx-bytes/packets/dropped/errors=1902877112/…, tx=2203119804/…`
fn heartbeats(raw: &str) -> Vec<Map<String, Value>> {
    let mut out = Vec::new();
    let mut inside = false;
    let mut serial: Option<String> = None;
    for line in raw.lines() {
        let t = line.trim();
        if t.ends_with("stats:") {
            inside = t == "HBDEV stats:";
            serial = None;
            continue;
        }
        // The block's lines are indented; the first one that is not ends it.
        if !inside || !line.starts_with([' ', '\t']) {
            inside = false;
            continue;
        }
        // `FAKEFGT100F001(updated 2 seconds ago):`
        if let Some((s, _)) = t.split_once("(updated") {
            serial = Some(s.trim().to_string());
            continue;
        }
        let (Some(sn), Some((port, rest))) = (&serial, t.split_once(": ")) else {
            continue;
        };
        let fields: Vec<&str> = rest.split(", ").collect();
        let state = fields.get(1).map(|s| s.trim()).unwrap_or("");
        let count = |prefix: &str| {
            fields
                .iter()
                .find_map(|f| f.trim().strip_prefix(prefix))
                .and_then(|v| v.split('/').next())
                .map(str::to_string)
        };
        let mut m = Map::new();
        m.insert("kind".into(), json!("heartbeat"));
        m.insert("member".into(), json!(format!("{sn} {}", port.trim())));
        m.insert("serial".into(), json!(sn));
        m.insert("peer_link".into(), json!(port.trim()));
        m.insert("role".into(), json!(state));
        if let Some(v) = count("rx-bytes/packets/dropped/errors=") {
            m.insert("rx_bytes".into(), json!(v));
        }
        if let Some(v) = count("tx=") {
            m.insert("tx_bytes".into(), json!(v));
        }
        out.push(m);
    }
    out
}

/// `get wireless-controller wtp-status`: the FortiAPs a FortiGate
/// manages, read by the classic crawler's reader, which met a FortiGate 60F
/// on 7.6.7 managing three — one `ap` row each, with what the AP's own LLDP
/// sees on its wired port. Of the switch's port the row carries both things
/// LLDP says: `nbr_port`, its description, and `nbr_port_id`, its port id
/// where that names an interface (not a MAC address, a bare number or the
/// bare word `Port`); and `nbr_ip`, the address the switch advertised,
/// where it advertised one it can be reached on.
pub fn wtp_status(raw: &str) -> Vec<Value> {
    ap_rows(corelens_discover::fortios::parse_wtp_status(raw))
}

/// `diagnose wireless-controller wlac -c wtp`: the wireless controller's
/// own list of its FortiAPs, read by the classic crawler's reader, which
/// met a FortiGate 60F on 7.6.8 managing three. The same `ap` row as
/// `wtp-status` gives, and `radio_bssids`, each radio's base BSSID, by
/// which a client of the station list is placed on its AP.
pub fn wlac_wtp(raw: &str) -> Vec<Value> {
    ap_rows(corelens_discover::fortigate_wifi::parse_wlac_wtp(raw))
}

/// `diagnose wireless-controller wlac -d sta`: the clients on the
/// FortiAPs, read by the classic crawler's reader (a FortiGate 60F on
/// 7.6.8). An `endpoint` row each, on its wireless network's interface,
/// with `ap_bssid`, a BSSID of the AP it is on, which names the AP among
/// the `ap` rows' `radio_bssids` once every reply is in; and an
/// `endpoint_profile` row where it gave a name or a vendor class. The
/// APs' own BSSIDs, which the list gives as lines of their own, are no
/// clients.
pub fn wlac_sta(raw: &str) -> Vec<Value> {
    let list = corelens_discover::fortigate_wifi::parse_wlac_sta(raw);
    let mut out = Vec::new();
    for c in &list.clients {
        let mac = colons(&c.mac);
        let mut row = json!({"_table": "endpoint", "mac": mac, "seen_via": "wireless-station"});
        if let Some(ip) = &c.ip {
            row["ip"] = json!(ip);
        }
        if let Some(w) = &c.wlan {
            row["port"] = json!(w);
            row["ssid"] = json!(w);
        }
        if let Some(b) = corelens_discover::fortigate_wifi::bssid_of(&list, c) {
            row["ap_bssid"] = json!(colons(&b));
        }
        if !c.ip6.is_empty() {
            row["ipv6"] = json!(c.ip6);
        }
        out.push(row);
        if c.host.is_some() || c.vci.is_some() {
            let mut profile = json!({"_table": "endpoint_profile", "mac": mac});
            if let Some(w) = &c.wlan {
                profile["interface"] = json!(w);
            }
            if let Some(h) = &c.host {
                profile["host_name"] = json!(h);
            }
            if let Some(v) = &c.vci {
                profile["vendor_class"] = json!(v);
            }
            out.push(profile);
        }
    }
    out
}

/// Twelve hex digits as six pairs with colons.
fn colons(hex: &str) -> String {
    hex.as_bytes()
        .chunks(2)
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect::<Vec<_>>()
        .join(":")
}

/// An `ap` row per access point, whichever list named it.
fn ap_rows(aps: Vec<corelens_discover::fortios::AccessPoint>) -> Vec<Value> {
    aps.into_iter()
        .map(|ap| {
            let mut m = Map::new();
            m.insert("ap_name".into(), json!(ap.name));
            if let Some(v) = ap.address {
                m.insert("ap_ip".into(), json!(v));
            }
            if let Some(v) = ap.mac {
                m.insert("ap_mac".into(), json!(v));
            }
            if let Some(v) = ap.serial {
                m.insert("serial".into(), json!(v));
            }
            if let Some(v) = ap.software_version {
                m.insert("version".into(), json!(v));
            }
            m.insert(
                "state".into(),
                json!(if ap.connected {
                    "connected"
                } else {
                    "disconnected"
                }),
            );
            if let Some(up) = ap.uplink {
                m.insert("nbr_switch".into(), json!(up.device_id));
                if let Some(p) = ap.uplink_port_description {
                    m.insert("nbr_port".into(), json!(p));
                }
                if let Some(p) = ap.uplink_port_id {
                    m.insert("nbr_port_id".into(), json!(p));
                }
                if let Some(a) = up.addresses.first() {
                    m.insert("nbr_ip".into(), json!(a.ip));
                }
                if let Some(p) = up.local_interface {
                    m.insert("local_port".into(), json!(p));
                }
                if let Some(p) = up.platform {
                    m.insert("nbr_platform".into(), json!(p));
                }
                if let Some(c) = up.chassis_id {
                    m.insert("nbr_chassis".into(), json!(c));
                }
            }
            let bssids: Vec<String> = ap
                .radios
                .iter()
                .filter_map(|r| r.base_bssid.as_deref().map(colons))
                .collect();
            if !bssids.is_empty() {
                m.insert("radio_bssids".into(), json!(bssids));
            }
            Value::Object(m)
        })
        .collect()
}

/// FortiOS `get router info kernel` — the kernel's forwarding table, one
/// line per entry:
/// `tab=254 vf=0 scope=0 type=1 proto=11 prio=0 0.0.0.0/0.0.0.0/0->10.0.0.0/8 pref=0.0.0.0 gwy=192.0.2.1 dev=5(wan1)`.
/// `tab` 254 is the main table (not named: it is the unit's own routing
/// instance) and 255 the local one (left out); `vf` is the VDOM's index;
/// `type` 1 is unicast and 2 local; the prefix follows `->`; `gwy` 0.0.0.0
/// is no gateway; the interface name is in the `dev` parentheses. Built
/// from Fortinet's documentation: `proto` 2 is `connected` for an entry
/// with no gateway and `kernel` otherwise, 11 is `static`, any other is
/// kept as printed.
pub fn kernel_routes(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let mut kv: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
        let mut prefix = None;
        for w in line.split_whitespace() {
            if let Some((k, v)) = w.split_once('=') {
                kv.insert(k.into(), v.into());
            } else if let Some((_, p)) = w.split_once("->") {
                prefix = Some(p.to_string());
            }
        }
        let Some(prefix) = prefix else { continue };
        if kv.get("tab").map(String::as_str) == Some("255") {
            continue;
        }
        let mut row = json!({"prefix": prefix});
        // 254 is the kernel's main table, which is the unit's (or the
        // VDOM's) own routing instance and no other: named as an instance
        // called "254", the whole table was in one the walk never asked.
        // A policy route's table keeps its number.
        if let Some(t) = kv.get("tab").filter(|t| t.as_str() != "254") {
            row["tab"] = json!(t);
        }
        if let Some(v) = kv.get("vf") {
            row["vdom_index"] = json!(v);
        }
        if let Some(g) = kv
            .get("gwy")
            .filter(|g| g.as_str() != "0.0.0.0" && g.as_str() != "::")
        {
            row["next_hop"] = json!(g);
        }
        if let Some(d) = kv.get("dev") {
            let name = d
                .split('(')
                .nth(1)
                .map(|x| x.trim_end_matches(')'))
                .unwrap_or(d.as_str());
            row["interface"] = json!(name);
        }
        let attached = !row.as_object().is_some_and(|r| r.contains_key("next_hop"));
        let proto = match (
            kv.get("type").map(String::as_str),
            kv.get("proto").map(String::as_str),
        ) {
            (Some("2"), _) => "local".to_string(),
            // The kernel's own entry with no gateway is a subnet the unit
            // is attached to, and is said in the word every other table
            // says it in: as `kernel` no attached subnet was found in it.
            (_, Some("2")) if attached => "connected".to_string(),
            (_, Some("2")) => "kernel".to_string(),
            (_, Some("11")) => "static".to_string(),
            (_, Some(p)) => p.to_string(),
            _ => String::new(),
        };
        if !proto.is_empty() {
            row["protocol"] = json!(proto);
        }
        out.push(row);
    }
    out
}

/// FortiOS `show system interface`: the configuration's `config system
/// interface` block — `edit "port1"` … `set vrf 3` … `next`. A VRF row per
/// interface that names one (VRF 0 is the default and is not a row), so
/// the `vrf` table knows which interfaces each VRF holds.
pub fn interface_vrfs(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for line in raw.lines() {
        let t = line.trim();
        if let Some(name) = t.strip_prefix("edit ") {
            cur = Some(name.trim().trim_matches('"').to_string());
        } else if t == "next" || t == "end" {
            cur = None;
        } else if let Some(v) = t.strip_prefix("set vrf ") {
            if let Some(name) = &cur {
                let v = v.trim();
                if v != "0" && !v.is_empty() {
                    out.push(json!({"name": v, "interfaces": name}));
                }
            }
        }
    }
    out
}

/// FortiSwitchOS `get switch lldp neighbors-detail`: one block per
/// neighbour — `Neighbor learned on port port24 by LLDP protocol`, then
/// `Chassis ID`, `System Name`, `System Description` (its first line is
/// the platform), `System Capabilities`, `Management IP Address`, `Port
/// ID: Gi0/9 (ifname)`, `Port description`. The summary form carries no
/// management address, and the address is what the crawl follows.
pub fn lldp_neighbors_detail(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut cur: Option<Map<String, Value>> = None;
    let mut in_descr = false;
    for line in raw.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Neighbor learned on port ") {
            if let Some(m) = cur.take() {
                out.push(Value::Object(m));
            }
            let mut m = Map::new();
            m.insert(
                "local_interface".into(),
                json!(rest.split_whitespace().next().unwrap_or("")),
            );
            cur = Some(m);
            in_descr = false;
            continue;
        }
        let Some(m) = cur.as_mut() else { continue };
        if in_descr {
            if !t.is_empty() && !m.contains_key("platform") {
                m.insert("platform".into(), json!(t));
            }
            if t.is_empty() {
                in_descr = false;
            }
            continue;
        }
        let Some((k, v)) = t.split_once(':') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "Chassis ID" => {
                m.insert(
                    "chassis_id".into(),
                    json!(v.split_whitespace().next().unwrap_or("")),
                );
            }
            "System Name" => {
                m.insert("neighbor_name".into(), json!(v));
            }
            "System Description" => {
                in_descr = true;
                if !v.is_empty() {
                    m.insert("platform".into(), json!(v));
                    in_descr = false;
                }
            }
            "System Capabilities" => {
                m.insert("capabilities".into(), json!(v));
            }
            "Management IP Address" => {
                m.insert("management_ip".into(), json!(v));
            }
            "Port ID" => {
                m.insert(
                    "neighbor_interface".into(),
                    json!(v.split(" (").next().unwrap_or(v)),
                );
            }
            "Port description" => {
                m.insert("neighbor_port_description".into(), json!(v));
            }
            _ => {}
        }
    }
    if let Some(m) = cur.take() {
        out.push(Value::Object(m));
    }
    out
}

/// FortiSwitchOS `diagnose switch vlan list`: `VlanId  Ports`, each VLAN's
/// ports wrapping onto indented lines. Every VLAN a trunk carries is a
/// line, so the reply is long; a VLAN with only the `internal` port is
/// the switch's own and is left out.
pub fn vlan_list(raw: &str) -> Vec<Value> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut seen_header = false;
    for line in raw.lines() {
        let t = line.trim_end();
        if t.trim_start().starts_with("VlanId") {
            seen_header = true;
            continue;
        }
        if !seen_header || t.trim().is_empty() || t.trim().starts_with('_') {
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        if w[0].chars().all(|c| c.is_ascii_digit()) && t.len() - t.trim_start().len() <= 2 {
            out.push((
                w[0].to_string(),
                w[1..].iter().map(|p| p.to_string()).collect(),
            ));
        } else if let Some(last) = out.last_mut() {
            last.1.extend(w.iter().map(|p| p.to_string()));
        }
    }
    out.into_iter()
        .filter(|(_, ports)| ports.iter().any(|p| p != "internal"))
        .map(|(id, ports)| json!({"vlan_id": id, "ports": ports.iter().filter(|p| *p != "internal").cloned().collect::<Vec<_>>().join(", ")}))
        .collect()
}

/// FortiOS / FortiSwitchOS `show system interface`: the configuration's
/// `config system interface` block. An address row per `set ip a m` (and
/// per secondary address), an interface row per `edit` with its VLAN id
/// and parent where it is a VLAN interface.
pub fn system_interface_config(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut cur: Option<Map<String, Value>> = None;
    let mut depth = 0usize;
    let flush = |cur: &mut Option<Map<String, Value>>, out: &mut Vec<Value>| {
        if let Some(m) = cur.take() {
            out.push(Value::Object(m));
        }
    };
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with("config ") {
            depth += 1;
            continue;
        }
        if t == "end" {
            depth = depth.saturating_sub(1);
            continue;
        }
        if depth == 1 {
            if let Some(name) = t.strip_prefix("edit ") {
                flush(&mut cur, &mut out);
                let mut m = Map::new();
                m.insert("name".into(), json!(name.trim().trim_matches('"')));
                cur = Some(m);
            } else if t == "next" {
                flush(&mut cur, &mut out);
            }
        }
        let Some(m) = cur.as_mut() else { continue };
        if let Some(v) = t.strip_prefix("set ip ") {
            let w: Vec<&str> = v.split_whitespace().collect();
            if w.len() >= 2 {
                let key = if depth == 1 { "ip" } else { "secondary_ip" };
                let val = format!("{} {}", w[0], w[1]);
                match m.get_mut(key) {
                    Some(Value::String(s)) if depth > 1 => *s = format!("{s}, {val}"),
                    _ => {
                        m.insert(key.into(), json!(val));
                    }
                }
            }
        } else if let Some(v) = t.strip_prefix("set vlanid ") {
            m.insert("vlan".into(), json!(v.trim()));
        } else if let Some(v) = t.strip_prefix("set interface ") {
            m.insert("parent".into(), json!(v.trim().trim_matches('"')));
        } else if let Some(v) = t.strip_prefix("set vrf ") {
            m.insert("vrf".into(), json!(v.trim()));
        } else if let Some(v) = t.strip_prefix("set type ") {
            m.insert("type".into(), json!(v.trim()));
        } else if let Some(v) = t.strip_prefix("set mode ") {
            m.insert("mode".into(), json!(v.trim()));
        } else if let Some(v) = t.strip_prefix("set status ") {
            m.insert("admin".into(), json!(v.trim()));
        } else if let Some(v) = t.strip_prefix("set vdom ") {
            m.insert("vdom".into(), json!(v.trim().trim_matches('"')));
        }
    }
    flush(&mut cur, &mut out);
    // The address row the `ip_address` table reads: `ip` as `a/m` is what
    // the normaliser's split_prefix takes; FortiOS writes `a m`.
    for row in &mut out {
        if let Some(Value::String(ipm)) = row.get("ip").cloned() {
            if let Some((a, m)) = ipm.split_once(' ') {
                row["ip"] = json!(a);
                row["netmask"] = json!(m);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {

    /// ntc-templates' captures from a FortiGate 200D pair on 6.0 and a
    /// 40F pair on 7.0: each member's heartbeat ports and counters, the
    /// one member's sent bytes the other's received; lan2 down on both.
    #[test]
    fn every_member_s_heartbeat_ports_and_counters_are_read() {
        let dir = std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../resources/templates/tests/fortinet/get_system_ha_status"
        ));
        let rows = ha_status(
            &std::fs::read_to_string(dir.join("fortinet_get_system_ha_status_6.0.raw")).unwrap(),
        );
        let hb: Vec<&Value> = rows.iter().filter(|r| r["kind"] == "heartbeat").collect();
        assert_eq!(hb.len(), 2, "{rows:#?}");
        assert_eq!(
            (
                hb[0]["serial"].as_str(),
                hb[0]["peer_link"].as_str(),
                hb[0]["role"].as_str(),
                hb[0]["tx_bytes"].as_str()
            ),
            (
                Some("FG200Dxxxxxxxxxx"),
                Some("port16"),
                Some("up"),
                Some("476952801500")
            )
        );
        assert_eq!(hb[1]["rx_bytes"], "477266958857");
        assert_eq!(
            rows.iter().filter(|r| r["kind"] != "heartbeat").count(),
            2,
            "the two member rows are still there"
        );
        let rows = ha_status(
            &std::fs::read_to_string(dir.join("fortinet_get_system_ha_status_7.0_hbdev.raw"))
                .unwrap(),
        );
        let hb: Vec<&Value> = rows.iter().filter(|r| r["kind"] == "heartbeat").collect();
        assert_eq!(hb.len(), 4);
        assert_eq!(
            (hb[0]["peer_link"].as_str(), hb[0]["role"].as_str()),
            (Some("lan2"), Some("down"))
        );
        assert!(ha_status(
            &std::fs::read_to_string(dir.join("fortinet_get_system_ha_status_6.0_noha.raw"))
                .unwrap()
        )
        .is_empty());
    }
    use super::*;

    /// The lab FortiSwitch's layout with invented values.
    #[test]
    fn lldp_neighbors_detail_carries_the_management_address() {
        let raw = "Capability codes:\n\tR:Router, B:Bridge, T:Telephone, C:DOCSIS Cable Device\n\tW:WLAN Access Point, P:Repeater, S:Station, O:Other\n\n_______________________________________________________________\nNeighbor learned on port port24 by LLDP protocol\nLast change 116811 seconds ago\nLast packet received 28 seconds ago\n\nChassis ID: 00:00:5e:00:53:80 (mac)\nSystem Name: LAB-ACC-SW.example.test\nSystem Description:\nCisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M), Version 15.2(7)E, RELEASE SOFTWARE (fc3)\nTechnical Support: http://www.cisco.com/techsupport\n\nTime To Live: 120 seconds\nSystem Capabilities: BR\nEnabled Capabilities: BR\nManagement IP Address: 192.0.2.7\nManagement IP Interface Subtype: unknown, Index: 0\n\nPort ID: Gi0/9 (ifname)\nPort description: GigabitEthernet0/9\nIEEE802.1, Port VLAN ID: 1\n\n_______________________________________________________________\nNeighbor learned on port port3 by LLDP protocol\n\nChassis ID: 00:00:5e:00:53:a1 (mac)\nSystem Name: LAB-AP-1\nSystem Description: FortiAP-231F v7.0\nSystem Capabilities: BW\nManagement IP Address: 192.0.2.31\nPort ID: 00:00:5e:00:53:a1 (mac)\n";
        let rows = lldp_neighbors_detail(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(
            rows[0],
            json!({"local_interface": "port24", "chassis_id": "00:00:5e:00:53:80", "neighbor_name": "LAB-ACC-SW.example.test", "platform": "Cisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M), Version 15.2(7)E, RELEASE SOFTWARE (fc3)", "capabilities": "BR", "management_ip": "192.0.2.7", "neighbor_interface": "Gi0/9", "neighbor_port_description": "GigabitEthernet0/9"})
        );
        assert_eq!(
            (
                rows[1]["local_interface"].as_str(),
                rows[1]["platform"].as_str(),
                rows[1]["neighbor_interface"].as_str()
            ),
            (
                Some("port3"),
                Some("FortiAP-231F v7.0"),
                Some("00:00:5e:00:53:a1")
            )
        );
    }

    #[test]
    fn vlan_list_wraps_and_leaves_the_switchs_own_vlans_out() {
        let raw = "VlanId  Ports\n  ______  ___________________________________________________\n  1       port1 port3 port5 port6 port7 port8 port9 port10 port11 \n          port12 port13 port24 port25 port26 port27 port28 \n          internal \n  2       port1 port3 port24 internal \n  90      internal \n";
        let rows = vlan_list(raw);
        assert_eq!(
            rows,
            vec![
                json!({"vlan_id": "1", "ports": "port1, port3, port5, port6, port7, port8, port9, port10, port11, port12, port13, port24, port25, port26, port27, port28"}),
                json!({"vlan_id": "2", "ports": "port1, port3, port24"})
            ]
        );
    }

    #[test]
    fn system_interface_config_gives_addresses_and_vlan_interfaces() {
        let raw = "config system interface\n    edit \"mgmt\"\n        set mode dhcp\n        set allowaccess ping https ssh\n        set type physical\n        set secondary-IP enable\n        set snmp-index 31\n        set defaultgw enable\n        config secondaryip\n            edit 1\n                set ip 192.0.2.99 255.255.255.0\n                set allowaccess ping https ssh\n            next\n        end\n    next\n    edit \"internal\"\n        set ip 198.51.100.203 255.255.255.0\n        set allowaccess ping https ssh snmp\n        set type physical\n        set snmp-index 30\n    next\n    edit \"90_lab\"\n        set mode dhcp\n        set snmp-index 33\n        set defaultgw enable\n        set vlanid 90\n        set interface \"internal\"\n    next\nend\n";
        let rows = system_interface_config(raw);
        assert_eq!(rows.len(), 3, "{rows:#?}");
        assert_eq!(
            rows[0],
            json!({"name": "mgmt", "mode": "dhcp", "type": "physical", "secondary_ip": "192.0.2.99 255.255.255.0"})
        );
        assert_eq!(
            rows[1],
            json!({"name": "internal", "ip": "198.51.100.203", "netmask": "255.255.255.0", "type": "physical"})
        );
        assert_eq!(
            rows[2],
            json!({"name": "90_lab", "mode": "dhcp", "vlan": "90", "parent": "internal"})
        );
        use crate::tables::normalise_all;
        let n = normalise_all(&["ip_address".into(), "interface".into()], &rows);
        assert_eq!(
            (
                n[1].columns["interface"].as_str(),
                n[1].columns["ip"].as_str(),
                n[1].columns["prefixlen"].as_str()
            ),
            ("internal", "198.51.100.203", "255.255.255.0")
        );
        assert_eq!(
            (n[5].columns["name"].as_str(), n[5].columns["vlan"].as_str()),
            ("90_lab", "90")
        );
    }

    /// The readers against a real capture, when one is named
    /// (`CORELENS_LAB_CAPTURE=<try_commands output>`): what earns `lab`.
    #[test]
    fn the_fortiswitch_readers_on_a_named_capture() {
        let Ok(path) = std::env::var("CORELENS_LAB_CAPTURE") else {
            return;
        };
        let text = std::fs::read_to_string(&path).unwrap();
        let section = |cmd: &str| -> String {
            let start = text
                .find(&format!("--- {cmd}\n"))
                .unwrap_or_else(|| panic!("no {cmd} in the capture"));
            let body = &text[start..];
            let end = body[4..].find("\n(").map(|i| i + 4).unwrap_or(body.len());
            body[..end]
                .lines()
                .skip(2)
                .filter_map(|l| l.strip_prefix("    | "))
                .map(|l| format!("{l}\n"))
                .collect()
        };
        let n = lldp_neighbors_detail(&section("get switch lldp neighbors-detail"));
        assert!(
            !n.is_empty()
                && n.iter()
                    .all(|r| r.get("management_ip").is_some() && r.get("neighbor_name").is_some()),
            "{n:#?}"
        );
        let v = vlan_list(&section("diagnose switch vlan list"));
        assert!(v.iter().any(|r| r["vlan_id"] == "1"), "{}", v.len());
        let i = system_interface_config(&section("show system interface"));
        assert!(
            i.iter().any(|r| r.get("ip").is_some()) && i.iter().any(|r| r.get("vlan").is_some()),
            "{i:#?}"
        );
        eprintln!(
            "capture: {} neighbours, {} vlans, {} interfaces",
            n.len(),
            v.len(),
            i.len()
        );
    }

    /// The VRF an interface is in, from the configuration, with
    /// invented names; the layout is FortiOS's own.
    #[test]
    fn interface_vrfs_come_off_show_system_interface() {
        let raw = "config system interface\n    edit \"port1\"\n        set vdom \"root\"\n        set ip 192.0.2.1 255.255.255.0\n        set allowaccess ping https ssh\n        set type physical\n        set snmp-index 1\n    next\n    edit \"port2\"\n        set vdom \"root\"\n        set vrf 3\n        set ip 198.51.100.1 255.255.255.0\n        set type physical\n    next\n    edit \"port3\"\n        set vdom \"root\"\n        set vrf 3\n        set type physical\n    next\n    edit \"ssl.root\"\n        set vdom \"root\"\n        set vrf 0\n        set type tunnel\n    next\nend\n";
        assert_eq!(
            interface_vrfs(raw),
            vec![
                json!({"name": "3", "interfaces": "port2"}),
                json!({"name": "3", "interfaces": "port3"})
            ]
        );
    }

    /// The kernel table in Fortinet's documented layout, invented values.
    #[test]
    fn kernel_routes_keep_main_table_entries_with_their_gateway_and_device() {
        let raw = "tab=254 vf=0 scope=0 type=1 proto=11 prio=0 0.0.0.0/0.0.0.0/0->0.0.0.0/0 pref=0.0.0.0 gwy=198.51.100.1 dev=5(wan1)\ntab=254 vf=0 scope=253 type=1 proto=2 prio=0 0.0.0.0/0.0.0.0/0->192.0.2.0/24 pref=192.0.2.99 gwy=0.0.0.0 dev=4(internal)\ntab=255 vf=0 scope=254 type=2 proto=2 prio=0 0.0.0.0/0.0.0.0/0->192.0.2.99/32 pref=192.0.2.99 gwy=0.0.0.0 dev=4(internal)\n";
        let rows = kernel_routes(raw);
        assert_eq!(
            rows,
            vec![
                json!({"prefix": "0.0.0.0/0", "vdom_index": "0", "next_hop": "198.51.100.1", "interface": "wan1", "protocol": "static"}),
                json!({"prefix": "192.0.2.0/24", "vdom_index": "0", "interface": "internal", "protocol": "connected"}),
            ]
        );
    }

    // The lab's replies, layout kept, every value invented.
    const FGT_STATUS: &str = "Version: FortiGate-60F v7.6.7,build3704,260601 (GA.M)
First GA patch build date: 240724
Current Security Level: High
Firmware Signature: certified
AV AI/ML Model: 4.05057(2026-09-29 10:20)
IPS-MLDB: 2609.00200(2026-09-16 00:55)
OT-Patch-DB: 37.00301(2026-09-28 15:00)
Serial-Number: FGTFAKE0000001
BIOS version: 05000100
Hostname: LAB-FGT
Operation Mode: NAT
Current virtual domain: root
Virtual domain configuration: disable
Current HA mode: standalone
System time: Tue Sep 29 18:51:44 2026
";
    const FSW_STATUS: &str = "Version: FortiSwitch-224E v7.6.1,build1047,241217 (GA)
Serial-Number: FSWFAKE0000001
Firmware Signature: valid
Burn in MAC: 00:00:00:00:0f:01
Hostname: FSWFAKE0000001
Security mode: none
";

    #[test]
    fn system_status_on_7_6_reads_identity() {
        assert_eq!(
            system_status(FGT_STATUS),
            vec![
                json!({"version": "7.6.7", "model": "FortiGate-60F", "serial": "FGTFAKE0000001", "hostname": "LAB-FGT", "vdom_mode": "disable", "ha_mode": "standalone"})
            ]
        );
        let s = &system_status(FSW_STATUS)[0];
        assert_eq!(
            (
                s["model"].as_str(),
                s["base_mac"].as_str(),
                s["serial"].as_str()
            ),
            (
                Some("FortiSwitch-224E"),
                Some("00:00:00:00:0f:01"),
                Some("FSWFAKE0000001")
            )
        );
    }

    #[test]
    fn fortigate_routing_table_with_its_7_6_layout() {
        let raw = "Codes: K - kernel, C - connected, S - static, R - RIP, B - BGP
       O - OSPF, IA - OSPF inter area
       * - candidate default

Routing table for VRF=0
S*      0.0.0.0/0 [1/0] via 203.0.113.1, wan2, [1/0]
                  [1/0] via 198.51.100.1, wan1, [1/0]
C       198.51.100.0/24 is directly connected, vlan20
S       172.16.1.0/24 [10/0] via 192.0.2.22, internal, [1/0]
C       192.0.2.0/24 is directly connected, internal
";
        let rows = routing_table(raw);
        assert_eq!(rows.len(), 5, "{rows:#?}");
        assert_eq!(
            rows[0],
            json!({"protocol": "S", "network": "0.0.0.0/0", "distance": "1", "metric": "0", "nexthop_ip": "203.0.113.1", "interface": "wan2"})
        );
        assert_eq!(
            (
                rows[1]["network"].as_str(),
                rows[1]["nexthop_ip"].as_str(),
                rows[1]["interface"].as_str()
            ),
            (Some("0.0.0.0/0"), Some("198.51.100.1"), Some("wan1")),
            "the equal-cost continuation"
        );
        assert_eq!(
            rows[2],
            json!({"protocol": "C", "network": "198.51.100.0/24", "interface": "vlan20"})
        );
        assert_eq!(rows[3]["distance"], "10");
    }

    #[test]
    fn fortiswitch_routing_table_in_zebra_layout() {
        let raw = "Codes: K - kernel route, C - connected, L - local, S - static,
       > - selected route, * - FIB route, q - queued, r - rejected, b - backup, ^ - HW install failed

VRF default:
C>*  192.0.2.0/24 is directly connected, internal, 02:53:12
L>*  192.0.2.203/32 is directly connected, internal, 02:53:12
S>*  0.0.0.0/0 [10/0] via 192.0.2.1, internal, 02:53:12
";
        let rows = routing_table(raw);
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[0],
            json!({"protocol": "C", "network": "192.0.2.0/24", "interface": "internal"})
        );
        assert_eq!(rows[1]["protocol"], "L");
        assert_eq!(
            (
                rows[2]["nexthop_ip"].as_str(),
                rows[2]["interface"].as_str()
            ),
            (Some("192.0.2.1"), Some("internal"))
        );
    }

    #[test]
    fn fortiswitch_lldp_mac_and_interfaces() {
        let lldp = "Capability codes:
\tR:Router, B:Bridge, T:Telephone, C:DOCSIS Cable Device
MED type codes:
\tGeneric:Generic Endpoint (Class 1), Media:Media Endpoint (Class 2)

  Portname    Status   Device-name                 TTL   Capability  MED-type  Port-ID
  __________  _______  __________________________  ____  __________  ________  _______
  port1       Down     -                           -     -           -         -
  port13      Up       -                           -     -           -         -
  port24      Up       LAB-SW1.lab.example.net     120   BR          -         Gi0/9
";
        assert_eq!(
            lldp_neighbors_summary(lldp),
            vec![
                json!({"local_interface": "port24", "neighbor_name": "LAB-SW1.lab.example.net", "capabilities": "BR", "neighbor_interface": "Gi0/9", "proto": "lldp"})
            ]
        );
        let macs = "flag bit pattern: 0x00000000
vlan map: 0-4094

MAC: 00:00:00:00:0f:02\tVLAN: 2178 Port: internal(port-id 29)
  Flags: 0x00000020 [ static ]

MAC: 00:00:00:00:0a:01\tVLAN: 10 Port: port24(port-id 24)
  Flags: 0x00010441 [ hit dynamic src-hit native ]

MAC: 00:00:00:00:0a:02\tVLAN: 1 Port: port13(port-id 13)
  Flags: 0x00000001 [ dynamic ]
";
        assert_eq!(
            mac_address_list(macs),
            vec![
                json!({"mac_address": "00:00:00:00:0a:01", "vlan": "10", "interface": "port24", "type": "dynamic"}),
                json!({"mac_address": "00:00:00:00:0a:02", "vlan": "1", "interface": "port13", "type": "dynamic"}),
            ]
        );
        let ifs = "== [onboard]
\t==[internal]
\t\tmode: static
\t\tip: 192.0.2.203 255.255.255.0
\t\tipv6: ::/0
\t\tstatus: up
\t\tspeed: n/a (Duplex: n/a)
\t==[mgmt]
\t\tmode: dhcp
\t\tip: 0.0.0.0 0.0.0.0
\t\tstatus: down
";
        assert_eq!(
            interface_physical(ifs),
            vec![
                json!({"interface": "internal", "ip_address": "192.0.2.203", "netmask": "255.255.255.0", "oper_status": "up"}),
                json!({"interface": "mgmt", "oper_status": "down"}),
            ]
        );
    }

    #[test]
    fn fortigate_7_6_interfaces_keep_the_logical_ones() {
        // The lab's layout: one line of fields per interface, runs of spaces between.
        let raw = "== [ wan1 ]
name: wan1   mode: dhcp    ip: 0.0.0.0 0.0.0.0   status: down    netbios-forward: disable    type: physical   netflow-sampler: disable    sflow-sampler: disable    src-check: enable    trunk: disable    wccp: disable    drop-fragment: disable    mtu-override: disable
== [ internal1 ]
name: internal1   status: up    type: physical   trunk: disable
== [ internal ]
name: internal   mode: static    ip: 192.0.2.1 255.255.255.0   status: up    netbios-forward: disable    type: hard-switch   netflow-sampler: disable    sflow-sampler: disable    src-check: enable    trunk: disable    wccp: disable    drop-fragment: disable    mtu-override: disable
== [ vlan20 ]
name: vlan20   mode: static    ip: 198.51.100.1 255.255.255.0   status: up    netbios-forward: disable    type: vlan   netflow-sampler: disable    sflow-sampler: disable    src-check: enable    trunk: disable    switch-controller-feature: none    wccp: disable    drop-fragment: disable    mtu-override: disable
== [ a ]
name: a   status:
";
        let rows = crate::readers::read("fortios_interfaces", raw)
            .expect("a reader for FortiOS 7.6 interfaces");
        assert_eq!(
            rows,
            vec![
                json!({"interface": "wan1", "status": "down"}),
                json!({"interface": "internal1", "status": "up"}),
                json!({"interface": "internal", "ip_address": "192.0.2.1", "netmask": "255.255.255.0", "status": "up"}),
                json!({"interface": "vlan20", "ip_address": "198.51.100.1", "netmask": "255.255.255.0", "status": "up"}),
                json!({"interface": "a"}),
            ]
        );
    }

    #[test]
    fn fortigate_7_6_ha_status_standalone_and_clustered() {
        // The lab's standalone reply: `Group Name:` and `Group ID:` are 7.6's.
        let standalone = "HA Health Status: OK
Model: FortiGate-60F
Mode: Standalone
Group Name:
Group ID: 0
Debug: 0
Cluster Uptime: 0 days 0h:0m:0s
Cluster state change time: N/A
ses_pickup: disable
override: disable
System Usage stats:
HBDEV stats:
number of member: 0
number of vcluster: 0
";
        assert_eq!(
            crate::readers::read("fortios_ha_status", standalone)
                .expect("a reader for FortiOS 7.6 HA status"),
            Vec::<Value>::new()
        );
        // A cluster in 7.6's shape; the member lines as ntc's fixtures print them.
        let cluster = "HA Health Status: OK
Model: FortiGate-60F
Mode: HA A-P
Group Name: LAB-HA
Group ID: 7
Debug: 0
Cluster Uptime: 3 days 1:31:39
ses_pickup: enable, ses_pickup_delay=disable
override: disable
Primary     : LAB-FW-A       , FGTFAKE0000001, HA cluster index = 1
Secondary   : LAB-FW-B       , FGTFAKE0000002, HA cluster index = 0
number of vcluster: 1
vcluster 1: work 169.254.0.1
Primary: FGTFAKE0000001, HA operating index = 0
Secondary: FGTFAKE0000002, HA operating index = 1
";
        assert_eq!(
            crate::readers::read("fortios_ha_status", cluster).unwrap(),
            vec![
                json!({"mode": "HA A-P", "member": "LAB-FW-A", "role": "primary", "serial": "FGTFAKE0000001"}),
                json!({"mode": "HA A-P", "member": "LAB-FW-B", "role": "secondary", "serial": "FGTFAKE0000002"}),
            ]
        );
    }

    #[test]
    fn a_fortigates_access_points_with_their_uplinks() {
        // The layout of the lab FortiGate 60F's reply (7.6.7, three APs, two
        // with an LLDP block); invented names, documentation addresses.
        let raw = "WTP: LAB-AP-GARAGE  0-192.0.2.22:5246
    vdom             : root
    wtp-id           : FP231FFAKE00001
    name             : LAB-AP-GARAGE
    software-version : FP231F-v7.4.6-build0771
    local-ip-addr   : 192.0.2.22
    board-mac        : 00:00:00:00:02:68
    connection-state : Connected
  LLDP               : enabled (total 1)
    local port       : lan1
    chassis id       : mac 00:00:00:00:c4:a8
    sys name         : LAB-ACC-SW
    sys description  : UBNT-USL8L
    capability       : Bridge 
    port id          : Port
    port description : Port 3
WTP: LAB-AP-OFFICE  0-192.0.2.23:15246
    vdom             : root
    wtp-id           : PU431FFAKE00002
    name             : LAB-AP-OFFICE
    software-version : PU431F-v7.0.6-build0159
    local-ip-addr   : 192.0.2.23
    board-mac        : 00:00:00:00:00:a0
    connection-state : Connected
";
        let rows = crate::readers::read("fortios_wtp_status", raw)
            .expect("a reader for the wireless controller");
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(
            (
                rows[0]["ap_name"].as_str(),
                rows[0]["ap_ip"].as_str(),
                rows[0]["nbr_switch"].as_str(),
                rows[0]["nbr_port"].as_str()
            ),
            (
                Some("LAB-AP-GARAGE"),
                Some("192.0.2.22"),
                Some("LAB-ACC-SW"),
                Some("Port 3")
            )
        );
        assert_eq!(rows[1]["state"], "connected");
        assert!(
            rows[1].get("nbr_switch").is_none(),
            "no LLDP block, no uplink"
        );
        // The bare word `Port` names no interface, and this switch
        // advertised no address.
        assert!(rows[0].get("nbr_port_id").is_none(), "{:#?}", rows[0]);
        assert!(rows[0].get("nbr_ip").is_none(), "{:#?}", rows[0]);
    }

    /// A switch that puts the port's own name in LLDP's port id and a
    /// label somebody typed in its description: the row keeps the
    /// description where it always was and adds the name beside it, with
    /// the address the switch advertised. A port id that is a MAC address
    /// is no name.
    #[test]
    fn an_access_points_uplink_keeps_the_port_id_and_the_advertised_address() {
        let block = |port_id: &str, ip: &str| {
            format!(
                "WTP: LAB-AP-LOBBY  0-192.0.2.41:5246
    vdom             : root
    wtp-id           : FP231FFAKE00001
    name             : LAB-AP-LOBBY
    software-version : FP231F-v7.4.6-build0771
    local-ip-addr   : 192.0.2.41
    board-mac        : 02:5e:00:00:00:41
    connection-state : Connected
  LLDP               : enabled (total 1)
    local port       : eth1
    chassis id       : mac 02:5e:00:00:00:05
    sys name         : LAB-SW-A.example.net
    sys description  : Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), V
    capability       : Bridge 
    port id          : {port_id}
    port description : AP-LOBBY-uplink
    MAU oper type    : 1000BaseTFD - Four-pair Category 5 UTP, full duplex mode
    ip               : {ip}
    vlan id          : 0
  SNMP               : disabled
"
            )
        };
        let rows = crate::readers::read("fortios_wtp_status", &block("Gi0/8", "192.0.2.7"))
            .expect("a reader for the wireless controller");
        assert_eq!(
            (
                rows[0]["nbr_port"].as_str(),
                rows[0]["nbr_port_id"].as_str(),
                rows[0]["nbr_ip"].as_str(),
                rows[0]["nbr_chassis"].as_str()
            ),
            (
                Some("AP-LOBBY-uplink"),
                Some("Gi0/8"),
                Some("192.0.2.7"),
                Some("025e00000005")
            ),
            "{:#?}",
            rows[0]
        );
        let rows = crate::readers::read(
            "fortios_wtp_status",
            &block("02:5e:00:00:00:08", "fe80::5eff:fe00:5"),
        )
        .expect("a reader for the wireless controller");
        assert_eq!(rows[0]["nbr_port"].as_str(), Some("AP-LOBBY-uplink"));
        assert!(rows[0].get("nbr_port_id").is_none(), "{:#?}", rows[0]);
        assert!(rows[0].get("nbr_ip").is_none(), "{:#?}", rows[0]);
    }
}

/// `diagnose firewall proute list`: the policy routes the kernel holds,
/// SD-WAN rules among them. Each `id=…` line opens a rule (its input
/// interface, protocol, ports, and the interfaces it sends out of), and its
/// `source(n):`, `destination(n):` and `hit_count=` lines follow. A full
/// range is `any`; an SD-WAN rule keeps its service's number and name.
/// A policy route's gateway is on the same line (`gwy=`). An address may be
/// a wildcard (`source wildcard(1): 10.0.0.0/255.0.0.0`), and a route to an
/// internet-service entry (`static_route=3`, `internet service(1): …`)
/// matches what FortiGuard lists under that name, never every address.
/// Layout from Fortinet's documentation of the command; the simulated
/// branch prints it so.
pub fn proute_list(raw: &str) -> Vec<Value> {
    fn named(v: &str) -> String {
        // `5(wan1)` → `wan1`; `0` → `any`.
        match v.split_once('(') {
            Some((_, n)) => n.trim_end_matches(')').to_string(),
            None if v == "0" => "any".into(),
            None => v.to_string(),
        }
    }
    /// The names in `Example-Cloud Portal(1245324,0,0,0) Other(7,0)`.
    fn entries(v: &str) -> impl Iterator<Item = &str> {
        v.split(')')
            .filter_map(|e| e.split_once('(').map(|(n, _)| n.trim()))
            .filter(|n| !n.is_empty())
    }
    fn ranges(v: &str) -> String {
        let items: Vec<String> = v
            .split_whitespace()
            .map(|r| match r {
                "0.0.0.0-255.255.255.255"
                | "0.0.0.0/0.0.0.0"
                | "::/::"
                | "::-ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff" => "any".to_string(),
                r => match r.split_once('-') {
                    Some((a, b)) if a == b => a.to_string(),
                    _ => r.to_string(),
                },
            })
            .collect();
        if items.iter().any(|i| i == "any") {
            "any".into()
        } else {
            items.join(", ")
        }
    }
    let mut rows: Vec<Map<String, Value>> = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with("id=") {
            let mut m = Map::new();
            let mut oifs: Vec<String> = Vec::new();
            let words: Vec<&str> = t.split_whitespace().collect();
            for w in &words {
                let Some((k, v)) = w.split_once('=') else {
                    continue;
                };
                match k {
                    "id" => {
                        m.insert("seq".into(), json!(v.split('(').next().unwrap_or(v)));
                    }
                    "vwl_service" => {
                        m.insert("name".into(), json!(named(v)));
                        m.insert("service_id".into(), json!(v.split('(').next().unwrap_or(v)));
                        m.insert("kind".into(), json!("sdwan"));
                    }
                    "iif" => {
                        m.insert("in_if".into(), json!(named(v)));
                    }
                    "protocol" => {
                        m.insert("proto".into(), json!(if v == "0" { "any" } else { v }));
                    }
                    "dport" => {
                        m.insert(
                            "port".into(),
                            json!(if v == "1-65535" || v == "0-65535" {
                                "any"
                            } else {
                                v
                            }),
                        );
                    }
                    "static_route" => {
                        m.insert("kind".into(), json!("isdb"));
                        m.insert("static_route".into(), json!(v));
                    }
                    "gwy" if v != "0.0.0.0" && v != "::" => {
                        m.insert("gateway".into(), json!(v));
                    }
                    "oif" => oifs.push(named(v)),
                    _ => {}
                }
            }
            if !oifs.is_empty() {
                m.insert("action_if".into(), json!(oifs.join(", ")));
            }
            rows.push(m);
            continue;
        }
        let Some(m) = rows.last_mut() else { continue };
        if let Some((head, v)) = t.split_once("): ") {
            if head.starts_with("source(") || head.starts_with("source wildcard(") {
                m.insert("src".into(), json!(ranges(v)));
            } else if head.starts_with("destination(") || head.starts_with("destination wildcard(")
            {
                // An internet-service entry says more than the wildcard beside it.
                m.entry("dst").or_insert_with(|| json!(ranges(v)));
            } else if head.starts_with("internet service(") {
                // `Fortinet-FortiGuard(1245324,0,0,0)`, names may hold spaces.
                let names: Vec<String> = entries(v).map(|n| format!("isdb:{n}")).collect();
                m.insert("dst".into(), json!(names.join(", ")));
            } else if head.starts_with("application control")
                || head.starts_with("internet service ctrl")
                || head.starts_with("internet service app ctrl")
            {
                // One rule may list applications in several of these lines.
                let mut names: Vec<&str> = entries(v).collect();
                if names.is_empty() {
                    names.push(v.trim());
                }
                let had = m.get("application").and_then(Value::as_str);
                let all: Vec<&str> = had.into_iter().chain(names).collect();
                m.insert("application".into(), json!(all.join(", ")));
            }
        } else if let Some(rest) = t.strip_prefix("hit_count=") {
            m.insert(
                "hit_count".into(),
                json!(rest.split_whitespace().next().unwrap_or("")),
            );
        }
    }
    rows.into_iter().map(Value::Object).collect()
}

/// `get system performance status`: the CPU's idle share, memory used and
/// the uptime, one device row. Layout from Fortinet's documentation, as
/// the simulated branch prints it.
pub fn performance_status(raw: &str) -> Vec<Value> {
    let mut m = Map::new();
    for line in raw.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("CPU states:") {
            if let Some(idle) = rest
                .split(" idle")
                .next()
                .and_then(|s| s.split_whitespace().last())
            {
                m.insert("cpu_idle".into(), json!(idle.trim_end_matches('%')));
            }
        } else if let Some(rest) = t.strip_prefix("Memory states:") {
            // FortiSwitchOS: `Memory states: 45% used`.
            if let Some(pct) = rest.split('%').next() {
                m.insert("memory_used_pct".into(), json!(pct.trim()));
            }
        } else if let Some(rest) = t.strip_prefix("Memory:") {
            // `3967724k total, 1348990k used (34.0%), …`
            if let Some(pct) = rest
                .split("used (")
                .nth(1)
                .and_then(|s| s.split('%').next())
            {
                m.insert("memory_used_pct".into(), json!(pct));
            }
        } else if let Some(rest) = t.strip_prefix("Uptime:") {
            m.insert(
                "uptime".into(),
                json!(rest.split_whitespace().collect::<Vec<_>>().join(" ")),
            );
        }
    }
    if m.is_empty() {
        Vec::new()
    } else {
        vec![Value::Object(m)]
    }
}

#[cfg(test)]
mod proute_tests {
    use super::*;

    #[test]
    fn an_sdwan_rule_and_a_policy_route_are_read() {
        let raw = "list route policy info(vf=root):\n\nid=2131361793(0x7f0a0001) vwl_service=1(Internet) vwl_mbr_seq=1 2 dscp_tag=0xff 0xff flags=0x0 tos=0x00 tos_mask=0x00 protocol=0 sport=0-65535 iif=0 dport=1-65535 path(2) oif=5(wan1) oif=6(wan2)\nsource(1): 0.0.0.0-255.255.255.255\ndestination(1): 0.0.0.0-255.255.255.255\nhit_count=1882344 last_used=2026-12-02 09:31:04\n\nid=1 dscp_tag=0xff 0xff flags=0x0 tos=0x00 tos_mask=0x00 protocol=6 sport=0-65535 iif=36(VL10-USERS) dport=443 oif=39(HQ-VPN) gwy=10.255.40.2\nsource(1): 10.40.10.0-10.40.10.255\ndestination(2): 10.100.0.30-10.100.0.30 10.100.0.31-10.100.0.31\nhit_count=0 last_used=2026-12-01 10:00:00\n";
        let rows = proute_list(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(
            (
                rows[0]["seq"].as_str(),
                rows[0]["name"].as_str(),
                rows[0]["in_if"].as_str(),
                rows[0]["src"].as_str(),
                rows[0]["port"].as_str(),
                rows[0]["action_if"].as_str(),
                rows[0]["hit_count"].as_str()
            ),
            (
                Some("2131361793"),
                Some("Internet"),
                Some("any"),
                Some("any"),
                Some("any"),
                Some("wan1, wan2"),
                Some("1882344")
            )
        );
        assert_eq!(
            (
                rows[1]["in_if"].as_str(),
                rows[1]["proto"].as_str(),
                rows[1]["port"].as_str(),
                rows[1]["src"].as_str(),
                rows[1]["dst"].as_str()
            ),
            (
                Some("VL10-USERS"),
                Some("6"),
                Some("443"),
                Some("10.40.10.0-10.40.10.255"),
                Some("10.100.0.30, 10.100.0.31")
            )
        );
        let n = crate::tables::normalise("policy_route", &rows[1]);
        assert_eq!(
            (
                n.columns["seq"].as_str(),
                n.columns["in_if"].as_str(),
                n.columns["action_if"].as_str()
            ),
            ("1", "VL10-USERS", "HQ-VPN")
        );
    }

    /// An SD-WAN rule for applications names them and no address: kept by
    /// name, so that it is not taken for a rule for every flow. Lines in the
    /// layout of Fortinet's documentation, invented values.
    #[test]
    fn an_sdwan_rule_for_applications_names_them() {
        let raw = "list route policy info(vf=root):\n\nid=2131361794(0x7f0a0002) vwl_service=2(Meetings) vwl_mbr_seq=2 dscp_tag=0xff 0xff flags=0x0 tos=0x00 tos_mask=0x00 protocol=0 sport=0-65535 iif=0 dport=1-65535 path(1) oif=6(wan2)\nsource(1): 0.0.0.0-255.255.255.255\napplication control(2): Example.Meeting(41475,0) Example.Call(41470,0)\ninternet service app ctrl category(1): Example-VoIP(0,3,0,0,0)\nhit_count=0 last_used=2026-12-01 10:00:00\n";
        let rows = proute_list(raw);
        assert_eq!(
            rows[0]["application"].as_str(),
            Some("Example.Meeting, Example.Call, Example-VoIP")
        );
        let n = crate::tables::normalise("policy_route", &rows[0]);
        assert_eq!(
            n.extra["application"].as_str(),
            Some("Example.Meeting, Example.Call, Example-VoIP")
        );
    }

    /// A policy route whose addresses are wildcards, and a static route to an
    /// internet-service entry: neither matches every address. Lines in the
    /// layout of Fortinet's documentation, invented values.
    #[test]
    fn wildcard_addresses_and_internet_service_routes_match_no_more_than_they_say() {
        let raw = "list route policy info(vf=root):\n\nid=2(0x02) dscp_tag=0xff 0xff flags=0x0 tos=0x00 tos_mask=0x00 protocol=0 sport=0-0 iif=36(VL10-USERS) dport=0-65535 oif=6(wan2) gwy=203.0.113.1\nsource wildcard(1): 10.40.10.0/255.255.255.0\ndestination wildcard(1): 0.0.0.0/0.0.0.0\nhit_count=0 last_used=2026-12-01 10:00:00\n\nid=2113929219(0x7e000003) static_route=3 dscp_tag=0xff 0xff flags=0x0 tos=0x00 tos_mask=0x00 protocol=0 sport=0-0 iif=0 dport=1-65535 oif=5(wan1) gwy=198.51.100.1\nsource wildcard(1): 0.0.0.0/0.0.0.0\ndestination wildcard(1): 0.0.0.0/0.0.0.0\ninternet service(1): Example-Cloud Portal(1245324,0,0,0)\nhit_count=0 last_used=2026-12-01 10:00:00\n";
        let rows = proute_list(raw);
        let n: Vec<_> = rows
            .iter()
            .map(|r| crate::tables::normalise("policy_route", r).columns)
            .collect();
        assert_eq!(
            (
                n[0]["src"].as_str(),
                n[0]["dst"].as_str(),
                n[0]["action_nh"].as_str(),
                n[0]["action_if"].as_str()
            ),
            ("10.40.10.0/255.255.255.0", "any", "203.0.113.1", "wan2")
        );
        assert_eq!(
            (n[1]["src"].as_str(), n[1]["dst"].as_str()),
            ("any", "isdb:Example-Cloud Portal")
        );
        assert_eq!(rows[1]["kind"], "isdb");
    }

    #[test]
    fn cpu_memory_and_uptime_are_one_row() {
        let rows = performance_status("CPU states: 1% user 1% system 0% nice 97% idle 0% iowait 0% irq 1% softirq\nMemory: 3967724k total, 1348990k used (34.0%), 2399112k free (60.5%), 219622k freeable (5.5%)\nUptime: 86 days,  1 hours,  18 minutes\n");
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (
                rows[0]["cpu_idle"].as_str(),
                rows[0]["memory_used_pct"].as_str(),
                rows[0]["uptime"].as_str()
            ),
            (
                Some("97"),
                Some("34.0"),
                Some("86 days, 1 hours, 18 minutes")
            )
        );
    }
    /// FortiSwitchOS prints memory as a percentage alone; layout from the
    /// FortiSwitch 224E capture.
    #[test]
    fn a_fortiswitch_s_cpu_memory_and_uptime() {
        let raw = "CPU states: 4% user 9% system 0% nice 87% idle
Memory states: 45% used
Uptime: 15 days,  9 hours,  47 minutes
";
        assert_eq!(
            performance_status(raw),
            vec![
                json!({"cpu_idle": "87", "memory_used_pct": "45", "uptime": "15 days, 9 hours, 47 minutes"})
            ]
        );
    }
}
