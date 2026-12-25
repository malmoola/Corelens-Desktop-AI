//! IOS XR replies that ntc's templates do not read, or stop on: `show lldp
//! neighbors detail` on a bundle member (its `Parent Interface:` line) and
//! `show bundle`. Met on a virtual XRv 9000 on IOS XR 7.2.2 in a lab
//! (`corelens-discover/fixtures/iosxrv9k722`, captured and anonymised).

use serde_json::{json, Map, Value};

/// `show lldp neighbors detail`, as ntc's `cisco_xr_show_lldp_neighbors_detail`
/// reads it and with its columns (the system description its first line),
/// and on past the line that template stops on: a bundle member's
/// `Parent Interface: Bundle-Ether1`, kept as `parent_interface`. A line
/// this reader does not know is passed over.
pub fn lldp_detail(raw: &str) -> Vec<Value> {
    const COLUMNS: [&str; 10] = [
        "local_interface",
        "chassis_id",
        "neighbor_port_description",
        "neighbor_port_id",
        "neighbor",
        "system_description",
        "capabilities",
        "management_ip",
        "management_ipv6",
        "mac_address",
    ];
    let mut rows = Vec::new();
    let mut row: Map<String, Value> = Map::new();
    let mut in_entry = false;
    // 0: not in a description; 1: its first line is next; 2: the rest of it.
    let mut description = 0;
    let record = |row: &mut Map<String, Value>, rows: &mut Vec<Value>| {
        if !row.is_empty() {
            let mut out = Map::new();
            for c in COLUMNS {
                out.insert(c.into(), row.get(c).cloned().unwrap_or(json!("")));
            }
            if let Some(p) = row.get("parent_interface") {
                out.insert("parent_interface".into(), p.clone());
            }
            rows.push(Value::Object(out));
        }
        row.clear();
    };
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim_end();
        if t.starts_with("--------------") {
            if in_entry {
                record(&mut row, &mut rows);
            }
            in_entry = true;
            description = 0;
            continue;
        }
        if !in_entry {
            continue;
        }
        if description == 1 {
            row.insert("system_description".into(), json!(t));
            description = 2;
            continue;
        }
        if description == 2 {
            if t.trim().is_empty() {
                description = 0;
            }
            continue;
        }
        if t.starts_with("Total entries displayed") {
            record(&mut row, &mut rows);
            in_entry = false;
            continue;
        }
        let Some((key, value)) = t.split_once(':') else {
            continue;
        };
        let value = value.trim();
        let column = match key.trim() {
            "Local Interface" => "local_interface",
            "Parent Interface" => "parent_interface",
            "Chassis id" => "chassis_id",
            "Port id" => "neighbor_port_id",
            "Port Description" => "neighbor_port_description",
            "System Name" => "neighbor",
            "System Description" => {
                description = 1;
                continue;
            }
            "Enabled Capabilities" => "capabilities",
            "IPv4 address" => "management_ip",
            "IPv6 address" => "management_ipv6",
            "Peer MAC Address" => "mac_address",
            _ => continue,
        };
        let value = match column {
            // The template's one-word columns.
            "local_interface" | "parent_interface" | "management_ip" | "management_ipv6" => {
                value.split_whitespace().next().unwrap_or("")
            }
            "chassis_id" if !is_dotted_mac(value) => continue,
            _ => value,
        };
        row.insert(column.into(), json!(value));
    }
    record(&mut row, &mut rows);
    rows
}

/// `aaaa.bbbb.cccc`, the only chassis ID form the template takes.
fn is_dotted_mac(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| p.len() == 4 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// `show bundle`: one row per bundle with its state, whether LACP runs on
/// it, and its member ports, each with its state on the bundle.
pub fn bundle(raw: &str) -> Vec<Value> {
    let mut rows: Vec<Value> = Vec::new();
    let mut current: Option<Map<String, Value>> = None;
    let mut members: Vec<(String, String)> = Vec::new();
    let mut in_ports = false;
    let flush = |current: &mut Option<Map<String, Value>>,
                 members: &mut Vec<(String, String)>,
                 rows: &mut Vec<Value>| {
        if let Some(mut b) = current.take() {
            b.insert(
                "members".into(),
                json!(members
                    .iter()
                    .map(|(p, _)| p.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")),
            );
            b.insert(
                "member_states".into(),
                json!(members
                    .iter()
                    .map(|(_, s)| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")),
            );
            rows.push(Value::Object(b));
        }
        members.clear();
    };
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        // A bundle's name stands alone at the start of its line.
        if !line.starts_with(' ')
            && (t.starts_with("Bundle-Ether") || t.starts_with("Bundle-POS"))
            && !t.contains(' ')
        {
            flush(&mut current, &mut members, &mut rows);
            let mut b = Map::new();
            b.insert("bundle_name".into(), json!(t));
            current = Some(b);
            in_ports = false;
            continue;
        }
        let Some(b) = current.as_mut() else { continue };
        if let Some(v) = t.strip_prefix("Status:") {
            b.insert("bundle_status".into(), json!(v.trim()));
        } else if let Some(v) = t.strip_prefix("LACP:") {
            let on = v.trim() == "Operational";
            b.insert("protocol".into(), json!(if on { "lacp" } else { "" }));
        } else if t.starts_with("Port ") && t.contains("Device") && t.contains("State") {
            in_ports = true;
        } else if in_ports {
            if t.is_empty() {
                in_ports = false;
                continue;
            }
            if t.starts_with('-') || !line.starts_with("  ") || line.starts_with("    ") {
                // The rule, or a member's note (`Link is Defaulted; …`).
                continue;
            }
            let w: Vec<&str> = t.split_whitespace().collect();
            if w.len() >= 3 {
                members.push((w[0].to_string(), w[2].to_string()));
            }
        }
    }
    flush(&mut current, &mut members, &mut rows);
    rows
}

/// `show route ipv6 unicast`: IOS XR's IPv6 table, each route with its
/// paths on the lines under it, and a connected one with its age and
/// interface there. ntc-templates' template of `show route` knows IPv4
/// addresses only and stops at the first of these lines.
///
/// From Cisco's IOS XR routing command reference.
pub fn ipv6_route(raw: &str) -> Vec<Value> {
    // `1w2d`, `3d04h`, `00:10:31`.
    let is_age = |w: &str| {
        let w = w.trim_end_matches(',');
        w.starts_with(|c: char| c.is_ascii_digit())
            && (w.chars().all(|c| c.is_ascii_digit() || c == ':')
                || w.chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, 'y' | 'w' | 'd' | 'h' | 'm')))
    };
    // `via 2001:db8::9 (nexthop in vrf default)`.
    let bare = |line: &str| match line.split_once(" (nexthop in vrf ") {
        Some((before, after)) => {
            let after = after.split_once(')').map_or("", |(_, a)| a);
            format!("{before}{after}")
        }
        None => line.to_string(),
    };
    let mut table = String::new();
    let mut connected: Option<String> = None;
    for line in raw.lines() {
        let line = bare(line.trim_end());
        if let Some(route) = connected.take() {
            let port = line.split_whitespace().find(|w| !is_age(w)).unwrap_or("");
            table.push_str(&format!("{route} {port}\n"));
        } else if line.ends_with("directly connected,") {
            connected = Some(line);
        } else if let Some((route, rest)) = line.split_once("directly connected, ") {
            let port = rest.split_whitespace().find(|w| !is_age(w)).unwrap_or("");
            table.push_str(&format!("{route}directly connected, {port}\n"));
        } else {
            table.push_str(&format!("{line}\n"));
        }
    }
    corelens_discover::routes::parse_routes(&table)
        .into_iter()
        .filter(|r| r.family == 6)
        .map(|r| {
            let mut m = Map::new();
            m.insert("prefix".into(), json!(r.prefix));
            m.insert("protocol".into(), json!(r.protocol));
            if let Some(ad) = r.distance {
                m.insert("ad".into(), json!(ad.to_string()));
            }
            if let Some(metric) = r.metric {
                m.insert("metric".into(), json!(metric.to_string()));
            }
            if !r.next_hops.is_empty() {
                m.insert("next_hop".into(), json!(r.next_hops.join(", ")));
            }
            if let Some(out) = r.interface {
                m.insert("interface".into(), json!(out));
            }
            Value::Object(m)
        })
        .collect()
}

/// `show bgp summary`, `show bgp vrf all summary` and `show bgp vpnv4
/// unicast summary`: under `Neighbor  Spk  AS  MsgRcvd …  Up/Down
/// St/PfxRcd` a line for each neighbour, an IPv6 address on a line of its
/// own with the rest under it. `VRF: <name>` opens each VRF's table. A
/// neighbour that sends prefixes is counted in the last column and is
/// established; another says its state there. ntc-templates' template of
/// this name reads the BGP table, not the summary.
///
/// From Cisco's IOS XR BGP command reference.
pub fn bgp_summary(raw: &str) -> Vec<Value> {
    let mut rows = Vec::new();
    let mut vrf: Option<String> = None;
    let mut in_table = false;
    let mut alone: Option<&str> = None;
    for line in raw.lines() {
        let t = line.trim();
        if let Some(name) = t.strip_prefix("VRF:") {
            vrf = Some(name.trim().to_string());
            in_table = false;
            continue;
        }
        let f: Vec<&str> = t.split_whitespace().collect();
        if f.first() == Some(&"Neighbor") && t.contains("St/PfxRcd") {
            in_table = true;
            continue;
        }
        if !in_table || f.is_empty() {
            continue;
        }
        let address = f[0].parse::<std::net::IpAddr>().is_ok();
        if address && f.len() == 1 {
            alone = Some(f[0]);
            continue;
        }
        let (neighbour, rest) = match alone.take() {
            Some(n) if !address => (n, &f[..]),
            _ if address => (f[0], &f[1..]),
            _ => {
                in_table = false;
                continue;
            }
        };
        // Spk, AS, received, sent, table version, two queues, up or down
        // since, then the state, which may be two words (`Idle (Admin)`).
        if rest.len() < 9 {
            continue;
        }
        let said = rest[8..].join(" ");
        let mut m = Map::new();
        m.insert("neighbor_ip".into(), json!(neighbour));
        m.insert("remote_as".into(), json!(rest[1]));
        m.insert("uptime".into(), json!(rest[7]));
        if said.chars().all(|c| c.is_ascii_digit()) {
            m.insert("state".into(), json!("Established"));
            m.insert("prefixes_received".into(), json!(said));
        } else {
            m.insert("state".into(), json!(said));
        }
        if let Some(v) = &vrf {
            m.insert("vrf".into(), json!(v));
        }
        rows.push(Value::Object(m));
    }
    rows
}

#[cfg(test)]
mod summary_tests {
    use super::*;

    #[test]
    fn an_ipv6_route_has_its_paths_from_the_lines_under_it() {
        let rows = ipv6_route("Thu Dec  4 10:15:22.481 UTC\n\nCodes: C - connected, S - static, R - RIP, B - BGP, (>) - Diversion path\n       O - OSPF, IA - OSPF inter area\n\nGateway of last resort is 2001:db8::1 to network ::/0\n\nS*   ::/0\n      [1/0] via 2001:db8::1, 1w2d\nC    2001:db8::/64 is directly connected,\n      1w2d, GigabitEthernet0/0/0/0\nL    2001:db8::7/128 is directly connected,\n      1w2d, GigabitEthernet0/0/0/0\nB    2001:db8:1::/48\n      [200/0] via 2001:db8:ffff::9 (nexthop in vrf default), 3d04h\nO    2001:db8:2::/64\n      [110/2] via fe80::9, 00:10:31, GigabitEthernet0/0/0/1\n");
        assert_eq!(
            rows,
            vec![
                json!({"prefix": "::/0", "protocol": "static", "ad": "1", "metric": "0", "next_hop": "2001:db8::1"}),
                json!({"prefix": "2001:db8::/64", "protocol": "connected", "interface": "GigabitEthernet0/0/0/0"}),
                json!({"prefix": "2001:db8::7/128", "protocol": "local", "interface": "GigabitEthernet0/0/0/0"}),
                json!({"prefix": "2001:db8:1::/48", "protocol": "bgp", "ad": "200", "metric": "0", "next_hop": "2001:db8:ffff::9"}),
                json!({"prefix": "2001:db8:2::/64", "protocol": "ospf", "ad": "110", "metric": "2", "next_hop": "fe80::9", "interface": "GigabitEthernet0/0/0/1"}),
            ]
        );
        assert!(ipv6_route("% No matching routes found\n").is_empty());
    }

    #[test]
    fn each_bgp_neighbour_has_its_as_state_and_vrf() {
        let rows = bgp_summary("Thu Dec  4 10:15:22.481 UTC\n\nVRF: default\n------------\n\nBGP router identifier 198.51.100.7, local AS number 64500\nBGP generic scan interval 60 secs\n\nProcess       RcvTblVer   bRIB/RIB   LabelVer  ImportVer  SendTblVer  StandbyVer\nSpeaker              14         14         14         14          14           0\n\nNeighbor        Spk    AS MsgRcvd MsgSent   TblVer  InQ OutQ  Up/Down  St/PfxRcd\n192.0.2.1         0 64496  120482  120477       14    0    0    12w3d          1\n192.0.2.9         0 64497       0       0        0    0    0 00:00:00 Idle (Admin)\n2001:db8::1\n                  0 64496  120482  120477       14    0    0    12w3d          4\n\nVRF: CUST-A\n-----------\nNeighbor        Spk    AS MsgRcvd MsgSent   TblVer  InQ OutQ  Up/Down  St/PfxRcd\n203.0.113.1       0 64499     482     477       14    0    0    1d03h          2\n");
        assert_eq!(rows.len(), 4, "{rows:#?}");
        assert_eq!(
            rows[0],
            json!({"neighbor_ip": "192.0.2.1", "remote_as": "64496", "uptime": "12w3d", "state": "Established", "prefixes_received": "1", "vrf": "default"})
        );
        assert_eq!(rows[1]["state"], "Idle (Admin)");
        assert_eq!(rows[2]["neighbor_ip"], "2001:db8::1");
        assert_eq!(rows[3]["vrf"], "CUST-A");
        assert!(bgp_summary("Thu Dec  4 10:15:22.481 UTC\n\n% None of the requested address families are configured for instance 'default'(32049)\n").is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lab(name: &str) -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../corelens-discover/fixtures/iosxrv9k722")
                .join(name),
        )
        .unwrap()
    }

    /// Where ntc's template reads a reply, this reader reads it the same.
    #[test]
    fn lldp_detail_reads_ntc_s_capture_as_its_template_does() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../resources/templates/tests/cisco_xr/show_lldp_neighbors_detail");
        let raw = std::fs::read_to_string(dir.join("cisco_xr_show_lldp_neighbors_detail_01.raw"))
            .unwrap();
        let want: serde_yaml_ng::Value = serde_yaml_ng::from_str(
            &std::fs::read_to_string(dir.join("cisco_xr_show_lldp_neighbors_detail_01.yml"))
                .unwrap(),
        )
        .unwrap();
        let want: Value = serde_json::to_value(&want["parsed_sample"]).unwrap();
        assert_eq!(Value::Array(lldp_detail(&raw)), want);
    }

    /// Two bundle members of a 7.2.2 router hear an IOS router: each entry
    /// names its parent bundle, the line ntc's template stops on.
    #[test]
    fn lldp_detail_of_a_7_2_2_bundle_member() {
        let rows = lldp_detail(&lab("show_lldp_neighbors_detail.txt"));
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(rows[0]["local_interface"], "GigabitEthernet0/0/0/0");
        assert_eq!(rows[0]["parent_interface"], "Bundle-Ether1");
        assert_eq!(rows[0]["neighbor"], "ra.example.net");
        assert_eq!(rows[0]["neighbor_port_id"], "Et0/1");
        assert_eq!(rows[0]["chassis_id"], "aabb.cc00.a000");
        assert_eq!(rows[0]["management_ip"], "192.0.2.52");
        assert!(rows[0]["system_description"]
            .as_str()
            .unwrap()
            .starts_with("Cisco IOS Software [IOSXE]"));
        assert_eq!(rows[1]["local_interface"], "GigabitEthernet0/0/0/1");
        let n = crate::tables::normalise("neighbor", &rows[1]);
        assert_eq!(n.columns["local_if"], "GigabitEthernet0/0/0/1");
        assert_eq!(n.columns["rem_sysname"], "ra.example.net");
    }

    /// The host name a 7.2.2 router gives under the timestamp line XR
    /// prints before every reply.
    #[test]
    fn a_7_2_2_router_s_host_name() {
        let rows = crate::readers::cisco::config_hostname(&lab("show_running_config_hostname.txt"));
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(rows[0]["hostname"], "xra");
    }

    /// A bundle whose partner sends no LACP: down, both members only
    /// configured, and still the bundle with its members.
    #[test]
    fn a_7_2_2_bundle_and_its_members() {
        let rows = bundle(&lab("show_bundle.txt"));
        assert_eq!(rows.len(), 1, "{rows:#?}");
        let b = &rows[0];
        assert_eq!(b["bundle_name"], "Bundle-Ether1");
        assert_eq!(b["bundle_status"], "Down");
        assert_eq!(b["protocol"], "lacp");
        assert_eq!(b["members"], "Gi0/0/0/0, Gi0/0/0/1");
        assert_eq!(b["member_states"], "Configured, Configured");
        let n = crate::tables::normalise("lag", b);
        assert_eq!(n.columns["name"], "Bundle-Ether1");
        assert_eq!(n.columns["members"], "Gi0/0/0/0, Gi0/0/0/1");
        assert_eq!(n.columns["state"], "Down");
    }
}
