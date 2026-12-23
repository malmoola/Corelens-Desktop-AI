//! AOS-CX's text replies that ntc's templates do not read, or stop on:
//! `show lldp neighbor-info detail` with a neighbour whose system
//! description runs over several lines (an IOS switch's does), `show
//! interface brief`, `show spanning-tree detail` and `show lacp interfaces`.
//! Met on a virtual AOS-CX 10.16 (Virtual.10.16.1006) pair in a lab
//! (`corelens-discover/fixtures/aoscx1016_a` and `_b`, captured and
//! anonymised).

use serde_json::{json, Map, Value};

use super::text::is_rule;

/// `Key : value` on one line, the key and the value trimmed.
fn field(line: &str) -> Option<(&str, &str)> {
    let (k, v) = line.split_once(':')?;
    let k = k.trim();
    (!k.is_empty() && !k.contains("  ")).then_some((k, v.trim()))
}

/// The column a field of an LLDP neighbour block is read into; a field
/// of the block that is read into none is still the block's (`None` only
/// for a line that is no field of it).
fn column_of(key: &str) -> Option<&'static str> {
    Some(match key {
        "Port" => "local_interface",
        "Neighbor Chassis-Name" | "Neighbor System-Name" => "neighbor_name",
        "Neighbor Chassis-Description" | "Neighbor System-Description" => "neighbor_description",
        "Neighbor Chassis-ID" => "chassis_id",
        "Neighbor Management-Address" => "mgmt_address",
        "Chassis Capabilities Available" => "capabilities_supported",
        "Chassis Capabilities Enabled" => "capabilities",
        "Neighbor Port-ID" => "neighbor_port_id",
        "Neighbor Port-Desc" => "neighbor_interface",
        k if k.starts_with("Neighbor ")
            || k.starts_with("Chassis ")
            || k.starts_with("Link aggregation")
            || k.starts_with("Aggregation ")
            || k.starts_with("PD ")
            || k.starts_with("PSE ")
            || k.starts_with("Power")
            || k.starts_with("MED ")
            || k.starts_with("Total ")
            || k == "TTL" =>
        {
            "_ignored"
        }
        _ => return None,
    })
}

/// `show lldp neighbor-info detail`: a block per local port, as ntc's
/// `aruba_aoscx_show_lldp_neighbors-info_detail` reads it and with its
/// columns, and where that template stops: a system description of several
/// lines (an IOS switch sends its copyright and build lines) is the
/// description, its lines joined by line ends, and a line this reader does
/// not know is passed over.
pub fn lldp_detail(raw: &str) -> Vec<Value> {
    const COLUMNS: [&str; 9] = [
        "local_interface",
        "chassis_id",
        "neighbor_name",
        "neighbor_description",
        "capabilities_supported",
        "capabilities",
        "mgmt_address",
        "neighbor_port_id",
        "neighbor_interface",
    ];
    let mut rows = Vec::new();
    let mut row: Map<String, Value> = Map::new();
    let mut in_description = false;
    let record = |row: &mut Map<String, Value>, rows: &mut Vec<Value>| {
        let has = |k: &str| {
            row.get(k)
                .and_then(Value::as_str)
                .is_some_and(|v| !v.is_empty())
        };
        if has("local_interface") && has("chassis_id") {
            let mut out = Map::new();
            for c in COLUMNS {
                out.insert(c.into(), row.get(c).cloned().unwrap_or(json!("")));
            }
            rows.push(Value::Object(out));
        }
        row.clear();
    };
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim_end();
        if is_rule(t) {
            in_description = false;
            record(&mut row, &mut rows);
            continue;
        }
        let known = field(t).and_then(|(key, value)| column_of(key).map(|c| (c, value)));
        let Some((column, value)) = known else {
            // A line under the description that is none of the block's own
            // fields is more of it (`Technical Support: http://…` too).
            if in_description && !t.trim().is_empty() {
                if let Some(Value::String(d)) = row.get_mut("neighbor_description") {
                    d.push('\n');
                    d.push_str(t.trim());
                }
            } else {
                in_description = false;
            }
            continue;
        };
        in_description = column == "neighbor_description";
        // The template's one-word columns take the first word.
        let one_word = !matches!(
            column,
            "neighbor_description" | "capabilities_supported" | "capabilities"
        );
        let value = if one_word {
            value.split_whitespace().next().unwrap_or("")
        } else {
            value
        };
        if !value.is_empty() && column != "_ignored" {
            row.insert(column.into(), json!(value));
        }
    }
    record(&mut row, &mut rows);
    rows
}

/// `show interface brief`: one row per port, `--` for nothing. The admin
/// state is `Enabled`, the link `Status`; a `Native VLAN` and `Mode` as the
/// switch prints them.
pub fn interface_brief(raw: &str) -> Vec<Value> {
    let mut rows = Vec::new();
    let lines: Vec<&str> = raw.lines().collect();
    let Some(head) = lines
        .iter()
        .position(|l| l.trim_start().starts_with("Port ") && l.contains("Status"))
    else {
        return rows;
    };
    let header = lines[head];
    let at = |name: &str| header.find(name);
    let (
        Some(native),
        Some(mode),
        Some(ty),
        Some(enabled),
        Some(status),
        Some(reason),
        Some(speed),
        Some(descr),
    ) = (
        at("Native"),
        at("Mode"),
        at("Type"),
        at("Enabled"),
        at("Status"),
        at("Reason"),
        at("Speed"),
        at("Description"),
    )
    else {
        return rows;
    };
    let cut = |l: &str, from: usize, to: Option<usize>| -> String {
        let end = to.unwrap_or(l.len()).min(l.len());
        let s = l.get(from.min(l.len())..end).unwrap_or("").trim();
        if s == "--" {
            String::new()
        } else {
            s.to_string()
        }
    };
    for l in &lines[head + 1..] {
        let t = l.trim();
        if t.is_empty() || is_rule(t) || l.starts_with(' ') {
            continue;
        }
        let name = t.split_whitespace().next().unwrap_or("");
        // Words wider than their column push the rest along: the row is
        // read by its words where the columns no longer line up.
        let words: Vec<&str> = t.split_whitespace().collect();
        // By bytes, as the header's offsets are: a line with a character
        // of several bytes across the offset is not one in columns.
        let aligned = l.len() >= enabled
            && l.get(..native)
                .is_some_and(|port| !port.trim().contains(' '));
        if !aligned || words.len() < 7 {
            continue;
        }
        let enabled_v = cut(l, enabled, Some(status));
        rows.push(json!({
            "interface": name,
            "native_vlan": cut(l, native, Some(mode)),
            "mode": cut(l, mode, Some(ty)),
            "type": cut(l, ty, Some(enabled)),
            "admin_state": match enabled_v.as_str() { "yes" => "up", "no" => "down", other => other },
            "oper_status": cut(l, status, Some(reason)),
            "reason": cut(l, reason, Some(speed)),
            "speed": cut(l, speed, Some(descr)),
            "description": cut(l, descr, None),
        }));
    }
    rows
}

/// `show spanning-tree` and `show spanning-tree detail`: one row per port
/// and instance (`MST0`, or a VLAN under Rapid PVST), with the bridge's own
/// identifier, the root's, and from the detail form the designated bridge
/// and port each port hears, in the columns the IOS reader gives.
pub fn spanning_tree(raw: &str) -> Vec<Value> {
    let mut rows: Vec<Value> = Vec::new();
    let mut instance = String::new();
    let mut root: (String, String) = Default::default();
    let mut bridge: (String, String) = Default::default();
    // Which identifier a `MAC-Address:` line belongs to.
    let mut reading: Option<&str> = None;
    let mut in_table = false;
    let mut detail_port: Option<usize> = None;
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        let first = t.split_whitespace().next().unwrap_or("");
        if (first.starts_with("MST") || first.starts_with("VLAN"))
            && first.len() > 3
            && t.split_whitespace().count() == 1
        {
            instance = first.to_string();
            in_table = false;
            detail_port = None;
            continue;
        }
        if let Some(rest) = t.strip_prefix("Root ID") {
            reading = Some("root");
            root.0 = rest.rsplit(':').next().unwrap_or("").trim().to_string();
            continue;
        }
        if let Some(rest) = t.strip_prefix("Bridge ID") {
            reading = Some("bridge");
            bridge.0 = rest.rsplit(':').next().unwrap_or("").trim().to_string();
            continue;
        }
        if let Some(mac) = t.strip_prefix("MAC-Address:") {
            let mac = mac.trim().to_string();
            match reading.take() {
                Some("root") => root.1 = mac,
                Some("bridge") => bridge.1 = mac,
                _ => {}
            }
            continue;
        }
        if t.starts_with("Port ") && t.contains(" Role ") && t.contains(" State ") {
            in_table = true;
            continue;
        }
        if in_table {
            if t.is_empty() {
                in_table = false;
                continue;
            }
            if is_rule(t) {
                continue;
            }
            let w: Vec<&str> = t.split_whitespace().collect();
            if w.len() >= 5 {
                rows.push(json!({
                    "instance": instance,
                    "interface": w[0],
                    "role": w[1].to_ascii_lowercase(),
                    "state": w[2].to_ascii_lowercase(),
                    "cost": w[3],
                    "port_priority": w[4],
                    "bridge_priority": bridge.0,
                    "bridge_mac": bridge.1,
                    "root_mac": root.1,
                }));
            }
            continue;
        }
        // The detail form: `Port 1/1/3 id 3`, then what that port hears.
        if let Some(rest) = t.strip_prefix("Port ") {
            let w: Vec<&str> = rest.split_whitespace().collect();
            if let [name, "id", id, ..] = w[..] {
                detail_port = rows
                    .iter()
                    .position(|r| r["instance"] == instance.as_str() && r["interface"] == name);
                if let Some(i) = detail_port {
                    rows[i]["port_id"] = json!(id);
                }
            }
            continue;
        }
        let Some(i) = detail_port else { continue };
        if let Some(rest) = t.strip_prefix("Designated bridge has priority") {
            let (prio, mac) = rest.split_once("Address:").unwrap_or((rest, ""));
            rows[i]["designated_bridge_priority"] =
                json!(prio.trim_start_matches([' ', ':']).trim());
            rows[i]["designated_bridge_mac"] = json!(mac.trim());
        } else if let Some(rest) = t.strip_prefix("Designated port id") {
            rows[i]["designated_port_id"] = json!(rest.trim_start_matches([' ', ':']).trim());
        }
    }
    rows
}

/// `show lacp interfaces`: each member's own LACP port number and its
/// bundle (interface rows), the bundles and their members (lag rows), the
/// switch's own LACP system ID (a device row), and what each member's
/// partner says of itself (neighbour rows, `proto: lacp`): the far
/// switch's system ID and its port number, which name the far port where
/// the far switch was collected.
pub fn lacp_interfaces(raw: &str) -> Vec<Value> {
    let mut rows = Vec::new();
    let mut part: Option<&str> = None;
    let mut own_system: Option<(String, String)> = None;
    let mut lags: Vec<(String, Vec<String>)> = Vec::new();
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if t.starts_with("Actor details") {
            part = Some("actor");
            continue;
        }
        if t.starts_with("Partner details") {
            part = Some("partner");
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        // `1/1/1  lag1  2  1  ALFNCD  02:cc:00:00:00:01  65534  1  up`
        let is_member = w.len() >= 8
            && w[0].contains('/')
            && w[1].starts_with("lag")
            && w[5].matches(':').count() == 5;
        if !is_member {
            continue;
        }
        let (port, lag, number, state, system, system_prio) = (w[0], w[1], w[2], w[4], w[5], w[6]);
        match part {
            Some("actor") => {
                rows.push(json!({"_table": "interface", "interface": port, "lacp_group": lag, "lacp_port_number": number, "lacp_port_state": state}));
                if own_system.is_none() {
                    own_system = Some((system_prio.to_string(), system.to_string()));
                }
                match lags.iter_mut().find(|(n, _)| n == lag) {
                    Some((_, m)) => m.push(port.to_string()),
                    None => lags.push((lag.to_string(), vec![port.to_string()])),
                }
            }
            Some("partner") => {
                rows.push(json!({"_table": "neighbor", "local_interface": port, "proto": "lacp", "group": lag, "partner_priority": system_prio, "remote_chassis_id": system, "remote_port_id": number, "partner_state": state}));
            }
            _ => {}
        }
    }
    for (name, members) in lags {
        rows.push(json!({"_table": "lag", "lag": name, "protocol": "lacp", "members": members.join(", ")}));
    }
    if let Some((prio, system)) = own_system {
        rows.push(json!({"_table": "device", "lacp_priority": prio, "lacp_system_id": system}));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::TABLE_KEY;

    fn lab(dir: &str, name: &str) -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../corelens-discover/fixtures")
                .join(dir)
                .join(name),
        )
        .unwrap()
    }

    fn ntc(name: &str) -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../resources/templates/tests/aruba_aoscx/show_lldp_neighbors-info_detail")
                .join(name),
        )
        .unwrap()
    }

    /// Where ntc's template reads a reply, this reader reads it the same.
    #[test]
    fn lldp_detail_reads_ntc_s_captures_as_its_template_does() {
        for n in [
            "show_lldp_neighbors-info_detail",
            "show_lldp_neighbors-info_detail_issue1453",
        ] {
            let raw = ntc(&format!("{n}.raw"));
            let want: serde_yaml_ng::Value =
                serde_yaml_ng::from_str(&ntc(&format!("{n}.yml"))).unwrap();
            let want: Value = serde_json::to_value(&want["parsed_sample"]).unwrap();
            assert_eq!(Value::Array(lldp_detail(&raw)), want, "{n}");
        }
    }

    /// A 10.16 switch hears its peer on its two LAG members and an IOS
    /// switch on its third port, whose system description is four lines:
    /// ntc's template stops on the second and the whole reply is lost.
    #[test]
    fn lldp_detail_of_a_10_16_switch_with_an_ios_neighbour() {
        let rows = lldp_detail(&lab("aoscx1016_a", "show_lldp_neighbor_info_detail.txt"));
        assert_eq!(rows.len(), 3, "{rows:#?}");
        assert_eq!(rows[0]["local_interface"], "1/1/1");
        assert_eq!(rows[0]["neighbor_name"], "cxb");
        assert_eq!(rows[0]["neighbor_port_id"], "1/1/1");
        assert_eq!(rows[2]["local_interface"], "1/1/3");
        assert_eq!(rows[2]["neighbor_name"], "swb.example.net");
        assert_eq!(rows[2]["neighbor_port_id"], "Et1/1");
        assert_eq!(rows[2]["neighbor_interface"], "Ethernet1/1");
        assert_eq!(rows[2]["mgmt_address"], "10.10.10.11");
        let d = rows[2]["neighbor_description"].as_str().unwrap();
        assert!(d.starts_with("Cisco IOS Software [IOSXE]"), "{d}");
        assert_eq!(d.lines().count(), 4, "{d}");
        let n = crate::tables::normalise("neighbor", &rows[2]);
        assert_eq!(n.columns["local_if"], "1/1/3");
        assert_eq!(n.columns["rem_sysname"], "swb.example.net");
    }

    #[test]
    fn interface_brief_of_a_10_16_switch() {
        let rows = interface_brief(&lab("aoscx1016_a", "show_interface_brief.txt"));
        let first = &rows[0];
        assert_eq!(first["interface"], "1/1/1");
        assert_eq!(first["native_vlan"], "1");
        assert_eq!(first["mode"], "trunk");
        assert_eq!(first["admin_state"], "up");
        assert_eq!(first["oper_status"], "up");
        assert_eq!(first["speed"], "1000");
        assert_eq!(first["description"], "");
        let down = rows.iter().find(|r| r["interface"] == "1/1/4").unwrap();
        assert_eq!(down["admin_state"], "down");
        assert_eq!(down["reason"], "Administratively down");
        assert!(rows
            .iter()
            .all(|r| !r["interface"].as_str().unwrap().is_empty()));
        let n = crate::tables::normalise("interface", first);
        assert_eq!(n.columns["name"], "1/1/1");
        assert_eq!(n.columns["mode"], "trunk");
    }

    /// MSTP on a 10.16 switch that is the root of MST0: its LAG and its
    /// port to an IOS switch, each with the bridge and port it hears.
    #[test]
    fn spanning_tree_detail_of_a_10_16_switch() {
        let rows = spanning_tree(&lab("aoscx1016_a", "show_spanning_tree_detail.txt"));
        assert_eq!(rows.len(), 2, "{rows:#?}");
        let lag = rows.iter().find(|r| r["interface"] == "lag1").unwrap();
        assert_eq!(lag["instance"], "MST0");
        assert_eq!(lag["role"], "designated");
        assert_eq!(lag["state"], "forwarding");
        assert_eq!(lag["cost"], "20000");
        assert_eq!(lag["port_id"], "769");
        assert_eq!(lag["bridge_priority"], "32768");
        assert_eq!(
            lag["root_mac"], lag["bridge_mac"],
            "this switch is the root"
        );
        assert_eq!(lag["designated_port_id"], "769");
        assert_eq!(lag["designated_bridge_mac"], lag["bridge_mac"]);
        let n = crate::tables::normalise("stp", lag);
        assert_eq!(n.columns["instance"], "MST0");
        assert_eq!(n.columns["role"], "designated");
        // The second switch is no root: it hears the first on its LAG.
        let b = spanning_tree(&lab("aoscx1016_b", "show_spanning_tree_detail.txt"));
        let lag_b = b.iter().find(|r| r["interface"] == "lag1").unwrap();
        assert_eq!(lag_b["role"], "root");
        assert_eq!(lag_b["designated_bridge_mac"], lag["bridge_mac"]);
        assert_eq!(lag_b["root_mac"], lag["bridge_mac"]);
    }

    /// The two 10.16 switches' one LAG, seen from the first: each member's
    /// partner is the second switch's system ID and the same port number.
    #[test]
    fn lacp_interfaces_of_a_10_16_pair() {
        let rows = lacp_interfaces(&lab("aoscx1016_a", "show_lacp_interfaces.txt"));
        let of = |t: &str| -> Vec<&Value> { rows.iter().filter(|r| r[TABLE_KEY] == t).collect() };
        assert_eq!(of("interface").len(), 2, "{rows:#?}");
        assert_eq!(of("interface")[1]["lacp_port_number"], "3");
        assert_eq!(of("lag").len(), 1);
        assert_eq!(of("lag")[0]["members"], "1/1/1, 1/1/2");
        let theirs = lacp_interfaces(&lab("aoscx1016_b", "show_lacp_interfaces.txt"));
        let their_id =
            theirs.iter().find(|r| r[TABLE_KEY] == "device").unwrap()["lacp_system_id"].clone();
        let partners = of("neighbor");
        assert_eq!(partners.len(), 2);
        assert!(partners.iter().all(|p| p["remote_chassis_id"] == their_id));
        assert_eq!(partners[0]["remote_port_id"], "2");
        let n = crate::tables::normalise("neighbor", partners[0]);
        assert_eq!(n.columns["local_if"], "1/1/1");
        let l = crate::tables::normalise("lag", of("lag")[0]);
        assert_eq!(l.columns["name"], "lag1");
        assert_eq!(l.columns["members"], "1/1/1, 1/1/2");
    }
}
