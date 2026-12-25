//! ExtremeXOS: `show version`, `show switch`, `show lldp neighbors` with
//! and without `detailed`, and `show iproute`.
//!
//! **Built from Extreme's ExtremeXOS command reference**, not met on a
//! device here: `verified: docs` until a capture. ntc-templates has no
//! template for any of the four.

use serde_json::{json, Map, Value};

/// `show version`: the release on the `Image` line and, on the `Switch`
/// line, the serial number after the part number. It names no model;
/// [`switch`] reads that.
pub fn version(raw: &str) -> Vec<Value> {
    let Some(release) = corelens_discover::release::release_in(raw) else {
        return Vec::new();
    };
    let mut m = Map::new();
    m.insert("os_version".into(), json!(release));
    // `Switch      : 800616-00-05 1629N-41573 Rev 5.0 BootROM: 2.0.1.7`
    let serial = raw.lines().find_map(|l| {
        let (key, value) = l.split_once(':')?;
        let mut words = value.split_whitespace();
        let part = words.next()?;
        (key.trim() == "Switch" && part.contains('-'))
            .then(|| words.next())
            .flatten()
            .filter(|s| *s != "Rev")
    });
    if let Some(s) = serial {
        m.insert("serial".into(), json!(s));
    }
    vec![Value::Object(m)]
}

/// `show switch`: the switch's own name, its MAC, its model (`System
/// Type`) and how long it has been up.
pub fn switch(raw: &str) -> Vec<Value> {
    let mut m = Map::new();
    for line in raw.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        let field = match key.trim() {
            "SysName" => "hostname",
            "System MAC" => "base_mac",
            "System Type" => "model",
            "System UpTime" => "uptime",
            _ => continue,
        };
        if !value.is_empty() && !m.contains_key(field) {
            m.insert(field.into(), json!(value));
        }
    }
    if m.is_empty() {
        return Vec::new();
    }
    vec![Value::Object(m)]
}

/// The neighbours, from `show lldp neighbors detailed` (a block for each,
/// under `LLDP Port 25 detected 1 neighbor`) or from the table `show lldp
/// neighbors` prints (`Port  Neighbor Chassis ID  Neighbor Port ID  TTL
/// Age  Neighbor System Name`).
pub fn lldp_neighbors(raw: &str) -> Vec<Value> {
    if raw.lines().any(|l| l.trim().starts_with("LLDP Port ")) {
        lldp_detail(raw)
    } else {
        lldp_table(raw)
    }
}

fn unquoted(v: &str) -> &str {
    v.trim().trim_matches('"').trim()
}

fn lldp_detail(raw: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut port = String::new();
    for line in raw.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("LLDP Port ") {
            port = rest.split_whitespace().next().unwrap_or("").to_string();
            continue;
        }
        if t.starts_with("Neighbor:") && !port.is_empty() {
            out.push(json!({"local_interface": port, "proto": "lldp"}));
            continue;
        }
        let Some(Value::Object(m)) = out.last_mut() else {
            continue;
        };
        // One line may hold a type and, after a semicolon, the value.
        for part in t.trim_start_matches("- ").split(';') {
            let Some((key, value)) = part.split_once(':') else {
                continue;
            };
            let field = match key
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .as_str()
            {
                "Chassis ID" => "chassis_id",
                "Port ID" => "neighbor_interface",
                "Port Description" => "port_description",
                "System Name" => "neighbor_name",
                "System Description" => "platform",
                "Enabled Capabilities" => "capabilities",
                "Management Address" => "mgmt_address",
                _ => continue,
            };
            let value = value.replace("\", \"", ", ");
            let value = unquoted(&value);
            if !value.is_empty() {
                m.entry(field).or_insert_with(|| json!(value));
            }
        }
    }
    out
}

fn lldp_table(raw: &str) -> Vec<Value> {
    raw.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let port = f.first()?;
            if f.len() < 5 || !port.starts_with(|c: char| c.is_ascii_digit()) {
                return None;
            }
            // Between the chassis and the TTL stands the port, which may
            // hold spaces; TTL and age are the last two numbers.
            let age = f
                .iter()
                .rposition(|w| w.chars().all(|c| c.is_ascii_digit()))?;
            if age < 4 || !f[age - 1].chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let mut m = Map::new();
            m.insert("local_interface".into(), json!(port));
            m.insert("proto".into(), json!("lldp"));
            m.insert("chassis_id".into(), json!(f[1]));
            m.insert(
                "neighbor_interface".into(),
                json!(unquoted(&f[2..age - 1].join(" "))),
            );
            let name = f[age + 1..].join(" ");
            if !name.is_empty() {
                m.insert("neighbor_name".into(), json!(unquoted(&name)));
            }
            Some(Value::Object(m))
        })
        .collect()
}

/// `show iproute`: `Ori  Destination  Gateway  Mtr  Flags  VLAN
/// Duration`, the origin led by `#` or `*` on a route the switch prefers
/// (`#` for unicast and multicast alike). A route it does not prefer
/// forwards nothing and is left out. A directly connected route's gateway
/// is the switch's own address, which is no next hop.
pub fn iproute(raw: &str) -> Vec<Value> {
    raw.lines()
        .filter_map(|line| {
            let origin = line
                .split_whitespace()
                .next()?
                .strip_prefix(['#', '*'])?
                .trim_start_matches(['@', '#', '*']);
            let line = line.replacen("Default Route", "0.0.0.0/0", 1);
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 6 {
                return None;
            }
            let (ip, len) = f[1].split_once('/')?;
            ip.parse::<std::net::IpAddr>().ok()?;
            len.parse::<u8>().ok()?;
            let mut m = Map::new();
            m.insert("prefix".into(), json!(f[1]));
            m.insert(
                "protocol".into(),
                json!(match origin {
                    "d" => "connected",
                    "s" => "static",
                    "o" | "o1" | "o2" | "oa" | "oe" | "or" => "ospf",
                    "be" | "bg" | "bi" => "bgp",
                    "r" => "rip",
                    "is" | "i1" | "i2" | "e1" | "e2" => "isis",
                    "b" => "blackhole",
                    other => other,
                }),
            );
            if f[2].parse::<std::net::IpAddr>().is_ok() && origin != "d" {
                m.insert("next_hop".into(), json!(f[2]));
            }
            if f[3].parse::<u32>().is_ok() {
                m.insert("metric".into(), json!(f[3]));
            }
            m.insert(
                "interface".into(),
                json!(if origin == "b" { "Null0" } else { f[5] }),
            );
            if let Some(age) = f.get(6) {
                m.insert("uptime".into(), json!(age));
            }
            Some(Value::Object(m))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    //! Layouts from Extreme's command reference, invented names and
    //! documentation addresses.
    use super::*;

    #[test]
    fn a_switch_names_its_release_and_serial_and_then_its_model() {
        assert_eq!(
            version("Switch      : 800000-00-05 FAKE0000001 Rev 5.0 BootROM: 2.0.1.7    IMG: 31.7.1.4\nPSU-1       : Internal PSU 800000-00-05 FAKE0000002\n\nImage   : ExtremeXOS version 31.7.1.4 by release-manager\n          on Wed Jan 10 07:22:05 EST 2024\nBootROM : Default 2.0.1.7     Alternate 2.0.1.7\n"),
            vec![json!({"os_version": "31.7.1.4", "serial": "FAKE0000001"})]
        );
        assert_eq!(
            switch("\nSysName:          ACC-ONE\nSysLocation:      \nSysContact:       support@example.com\nSystem MAC:       02:00:5E:00:00:05\nSystem Type:      X440G2-24p-10G4\n\nSysHealth check:  Enabled (Normal)\nCurrent Time:     Thu Dec  4 10:15:22 2025\nSystem UpTime:    3 days 4 hours 21 minutes 7 seconds \n"),
            vec![
                json!({"hostname": "ACC-ONE", "base_mac": "02:00:5E:00:00:05", "model": "X440G2-24p-10G4", "uptime": "3 days 4 hours 21 minutes 7 seconds"})
            ]
        );
        assert!(version("").is_empty() && switch("").is_empty());
    }

    #[test]
    fn a_neighbour_is_read_from_the_detail_and_from_the_table() {
        let detail = lldp_neighbors("\nLLDP Port 25 detected 1 neighbor\n  Neighbor: 02:00:5e:00:00:01/Ethernet1/0/5, age 24 seconds\n    - Chassis ID type: MAC address (4)\n      Chassis ID     : 02:00:5e:00:00:01\n    - Port ID type: Interface name (5)\n      Port ID     : \"Ethernet1/0/5\"\n    - Time To Live: 121 seconds\n    - System Name: \"core-one\"\n    - System Capabilities : \"Bridge\", \"Router\"\n      Enabled Capabilities: \"Bridge\", \"Router\"\n    - Management Address Subtype: IPv4 (1)\n      Management Address        : 192.0.2.1\n");
        assert_eq!(
            detail,
            vec![
                json!({"local_interface": "25", "proto": "lldp", "chassis_id": "02:00:5e:00:00:01", "neighbor_interface": "Ethernet1/0/5", "neighbor_name": "core-one", "capabilities": "Bridge, Router", "mgmt_address": "192.0.2.1"})
            ]
        );
        let table = lldp_neighbors("Port     Neighbor Chassis ID       Neighbor Port ID         TTL     Age     Neighbor System Name\n================================================================================================\n25       02:00:5e:00:00:01         Ethernet1/0/5            120     13      core-one\n26       02:00:5e:00:00:02         02:00:5e:00:00:02        120     9\n================================================================================================\nNOTE: The Chassis ID and/or Port ID might be truncated to fit the screen.\n");
        assert_eq!(table.len(), 2, "{table:#?}");
        assert_eq!(
            table[0],
            json!({"local_interface": "25", "proto": "lldp", "chassis_id": "02:00:5e:00:00:01", "neighbor_interface": "Ethernet1/0/5", "neighbor_name": "core-one"})
        );
    }

    #[test]
    fn the_routes_the_switch_prefers_are_read_with_their_vlan() {
        let rows = iproute("Ori  Destination        Gateway         Mtr  Flags         VLAN       Duration\n#s   Default Route      192.0.2.1       1    UG---S-um--f- MGMT       3d:4h:20m:1s\n#d   192.0.2.0/24       192.0.2.5       1    U------um--f- MGMT       3d:4h:21m:2s\n#oa  198.51.100.0/24    192.0.2.9       20   UG-D---um--f- CORE       0d:4h:21m:2s\n oa  198.51.100.0/24    192.0.2.8       90   UG-D---um---- CORE       0d:4h:21m:2s\n\nOrigin(Ori): (b) BlackHole, (be) EBGP, (bg) BGP, (bi) IBGP, (bo) BOOTP\n       (*) Preferred unicast route (@) Preferred multicast route\n       (#) Preferred unicast and multicast route\n");
        assert_eq!(rows.len(), 3, "{rows:#?}");
        assert_eq!(
            rows[0],
            json!({"prefix": "0.0.0.0/0", "protocol": "static", "next_hop": "192.0.2.1", "metric": "1", "interface": "MGMT", "uptime": "3d:4h:20m:1s"})
        );
        assert_eq!(rows[1]["protocol"], "connected");
        assert!(rows[1].get("next_hop").is_none());
        assert_eq!(rows[2]["protocol"], "ospf");
    }
}
