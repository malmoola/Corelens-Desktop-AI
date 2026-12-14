//! Routers with shells of their own: MikroTik RouterOS's `/ip neighbor
//! print` and `/interface print`, and lldpd's `show lldp neighbors detail` as VyOS
//! and Ubiquiti EdgeOS print it.
//!
//! **Built from vendor documentation** (MikroTik's RouterOS manual, IP >
//! Neighbor discovery; lldpd's `lldpcli` manual page, which both VyOS and
//! EdgeOS run), `verified: docs` until a capture. Each row is a neighbour
//! in the columns the `neighbor` table reads.

use serde_json::{json, Value};

/// A RouterOS `print` table: a header row led by `#` whose column names
/// start where each column starts (the flags sit unnamed between the number
/// and the first column), then one row per item, led by its number. Each
/// row as its columns by lower-case name, with the flags under `flags`.
fn routeros_table(raw: &str) -> Vec<std::collections::BTreeMap<String, String>> {
    let lines: Vec<&str> = raw.lines().collect();
    let Some(h) = lines.iter().position(|l| l.trim_start().starts_with('#')) else {
        return Vec::new();
    };
    let header = lines[h];
    let mut starts: Vec<(usize, String)> = Vec::new();
    let bytes = header.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b' ' && (i == 0 || bytes[i - 1] == b' ') {
            let end = header[i..].find(' ').map(|e| i + e).unwrap_or(header.len());
            starts.push((i, header[i..end].to_ascii_lowercase()));
            i = end;
        } else {
            i += 1;
        }
    }
    let slice = |row: &str, from: usize, to: usize| -> String {
        row.char_indices()
            .filter(|(k, _)| *k >= from && *k < to)
            .map(|(_, c)| c)
            .collect::<String>()
            .trim()
            .to_string()
    };
    let mut out = Vec::new();
    for row in &lines[h + 1..] {
        let lead = row.split_whitespace().next().unwrap_or("");
        if lead.is_empty() || !lead.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let mut cells = std::collections::BTreeMap::new();
        if let (Some(first), Some(second)) = (starts.first(), starts.get(1)) {
            let flags: String = slice(row, first.0, second.0)
                .chars()
                .filter(|c| c.is_ascii_uppercase())
                .collect();
            cells.insert("flags".to_string(), flags);
        }
        for (k, (from, name)) in starts.iter().enumerate().skip(1) {
            let to = starts.get(k + 1).map(|s| s.0).unwrap_or(usize::MAX);
            let v = slice(row, *from, to);
            if !v.is_empty() {
                cells.insert(name.clone(), v);
            }
        }
        out.push(cells);
    }
    out
}

/// RouterOS's `/ip neighbor print`, one row per neighbour. A neighbour
/// heard on a bridge port is listed as `ether2,bridge1`; the physical port
/// comes first. The discovery protocols (MNDP, CDP, LLDP) do not say the
/// far port in this view.
pub fn routeros_neighbors(raw: &str) -> Vec<Value> {
    routeros_table(raw)
        .into_iter()
        .filter_map(|c| {
            let local = c.get("interface")?.split(',').next()?.trim().to_string();
            let platform = [
                Some("MikroTik RouterOS"),
                c.get("version").map(String::as_str),
                c.get("board").map(String::as_str),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
            Some(json!({
                "local_interface": local,
                "neighbor_name": c.get("identity"),
                "chassis_id": c.get("mac-address"),
                "mgmt_address": c.get("address"),
                "platform": platform,
                "proto": "mndp",
            }))
        })
        .collect()
}

/// RouterOS's `/interface print`: each interface's name, type, MTU and MAC,
/// and whether it is running (flag `R`) or disabled (`X`).
pub fn routeros_interfaces(raw: &str) -> Vec<Value> {
    routeros_table(raw)
        .into_iter()
        .filter_map(|c| {
            let flags = c.get("flags").cloned().unwrap_or_default();
            Some(json!({
                "name": c.get("name")?,
                "type": c.get("type"),
                "mtu": c.get("actual-mtu"),
                "mac": c.get("mac-address"),
                "admin": if flags.contains('X') { "down" } else { "up" },
                "oper": if flags.contains('R') { "up" } else { "down" },
            }))
        })
        .collect()
}

/// lldpd's text detail (`lldpcli show neighbors details`, which VyOS and
/// EdgeOS print as `show lldp neighbors detail`): a block per neighbour
/// opened by `Interface: <port>, via: LLDP, …`, with `ChassisID: <type>
/// <value>`, `SysName`, `SysDescr`, `MgmtIP` (the first kept), `PortID:
/// <type> <value>` and `PortDescr`.
pub fn lldpd_detail(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut cur: Option<serde_json::Map<String, Value>> = None;
    let typed = |v: &str| -> String {
        // `mac 02:00:…`, `ifname eth1`, `local 5`: the value after its type.
        let mut words = v.splitn(2, char::is_whitespace);
        match (words.next(), words.next()) {
            (Some(_), Some(rest)) if !rest.trim().is_empty() => rest.trim().to_string(),
            (Some(only), _) => only.to_string(),
            _ => String::new(),
        }
    };
    for line in raw.lines() {
        let t = line.trim();
        let Some((key, value)) = t.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Interface" => {
                if let Some(m) = cur.take() {
                    out.push(Value::Object(m));
                }
                let port = value.split(',').next().unwrap_or("").trim();
                let mut m = serde_json::Map::new();
                m.insert("local_interface".into(), json!(port));
                m.insert("proto".into(), json!("lldp"));
                cur = Some(m);
            }
            k => {
                let Some(m) = cur.as_mut() else { continue };
                let (field, v) = match k {
                    "ChassisID" => ("chassis_id", typed(value)),
                    "SysName" => ("neighbor_name", value.to_string()),
                    "SysDescr" => ("platform", value.to_string()),
                    "MgmtIP" => ("mgmt_address", value.to_string()),
                    "PortID" => ("neighbor_interface", typed(value)),
                    "PortDescr" => ("port_description", value.to_string()),
                    _ => continue,
                };
                if !v.is_empty() && !m.contains_key(field) {
                    m.insert(field.into(), json!(v));
                }
            }
        }
    }
    if let Some(m) = cur.take() {
        out.push(Value::Object(m));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout of RouterOS 7's manual, with invented names and
    /// documentation addresses.
    #[test]
    fn each_routeros_neighbour_is_a_row_on_its_physical_port() {
        let raw = "Columns: INTERFACE, ADDRESS, MAC-ADDRESS, IDENTITY, VERSION, BOARD\n#  INTERFACE       ADDRESS      MAC-ADDRESS        IDENTITY  VERSION          BOARD\n0  ether2          192.0.2.2    02:00:5E:00:00:02  r-two     7.14.3 (stable)  RB5009\n1  ether3,bridge1  192.0.2.9    02:00:5E:00:00:09  sw-nine\n";
        let rows = routeros_neighbors(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(rows[0]["local_interface"], "ether2");
        assert_eq!(rows[0]["neighbor_name"], "r-two");
        assert_eq!(rows[0]["mgmt_address"], "192.0.2.2");
        assert_eq!(rows[0]["chassis_id"], "02:00:5E:00:00:02");
        assert_eq!(
            rows[0]["platform"],
            "MikroTik RouterOS 7.14.3 (stable) RB5009"
        );
        assert_eq!(rows[1]["local_interface"], "ether3");
        assert_eq!(rows[1]["neighbor_name"], "sw-nine");
        assert!(routeros_neighbors("bad command name neighbor (line 1 column 5)\n").is_empty());
    }

    /// RouterOS 7's layout, the flags between the number and the name.
    #[test]
    fn each_routeros_interface_has_its_mac_and_whether_it_runs() {
        let raw = "Flags: R - RUNNING; S - SLAVE; X - DISABLED\nColumns: NAME, TYPE, ACTUAL-MTU, L2MTU, MAX-L2MTU, MAC-ADDRESS\n #    NAME     TYPE    ACTUAL-MTU  L2MTU  MAX-L2MTU  MAC-ADDRESS      \n 0 R  ether1   ether         1500   1514       9796  02:00:5E:00:01:01\n 1 X  ether2   ether         1500   1514       9796  02:00:5E:00:01:02\n 2 R  bridge1  bridge        1500  65535             02:00:5E:00:01:03\n";
        let rows = routeros_interfaces(raw);
        assert_eq!(rows.len(), 3, "{rows:#?}");
        assert_eq!(rows[0]["name"], "ether1");
        assert_eq!(rows[0]["mac"], "02:00:5E:00:01:01");
        assert_eq!(rows[0]["mtu"], "1500");
        assert_eq!(
            (rows[0]["admin"].as_str(), rows[0]["oper"].as_str()),
            (Some("up"), Some("up"))
        );
        assert_eq!(
            (rows[1]["admin"].as_str(), rows[1]["oper"].as_str()),
            (Some("down"), Some("down"))
        );
        assert_eq!(rows[2]["mac"], "02:00:5E:00:01:03");
    }

    /// lldpd's detail as its manual page shows it, invented names.
    #[test]
    fn each_lldpd_block_is_a_neighbour_with_its_far_port() {
        let raw = "-------------------------------------------------------------------------------\nLLDP neighbors:\n-------------------------------------------------------------------------------\nInterface:    eth2, via: LLDP, RID: 1, Time: 2 days, 03:11:40\n  Chassis:     \n    ChassisID:    mac 02:00:5e:00:00:21\n    SysName:      edge-two\n    SysDescr:     VyOS 1.4.0\n    MgmtIP:       192.0.2.21\n    MgmtIP:       2001:db8::21\n    Capability:   Router, on\n  Port:        \n    PortID:       ifname eth5\n    PortDescr:    to edge-one\n    TTL:          120\n-------------------------------------------------------------------------------\nInterface:    eth3, via: LLDP, RID: 2, Time: 0 day, 00:10:00\n  Chassis:     \n    ChassisID:    mac 02:00:5e:00:00:22\n    SysName:      edge-three\n  Port:        \n    PortID:       mac 02:00:5e:00:00:22\n    PortDescr:    eth1\n";
        let rows = lldpd_detail(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(rows[0]["local_interface"], "eth2");
        assert_eq!(rows[0]["neighbor_name"], "edge-two");
        assert_eq!(rows[0]["neighbor_interface"], "eth5");
        assert_eq!(rows[0]["mgmt_address"], "192.0.2.21");
        assert_eq!(rows[0]["chassis_id"], "02:00:5e:00:00:21");
        assert_eq!(rows[1]["neighbor_interface"], "02:00:5e:00:00:22");
        assert_eq!(rows[1]["port_description"], "eth1");
        assert!(lldpd_detail("").is_empty());
    }
}
