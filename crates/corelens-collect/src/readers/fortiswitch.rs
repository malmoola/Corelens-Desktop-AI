//! FortiSwitchOS replies about the switch's own ports, VLANs and spanning
//! tree, which no template reads.
//!
//! **Written against a real capture**: a FortiSwitch 224E on FortiSwitchOS
//! 7.6.1. The test fixtures keep each reply's layout exactly, spacing and
//! tabs included, with every hostname, serial, MAC and address replaced by
//! an invented one.

use serde_json::{json, Map, Value};

/// The `key: value` cells of one line of a `get` listing, which separates
/// them by runs of spaces; a value holds single spaces at most
/// (`link-status: up (1000Mbps full-duplex)`).
fn cells(line: &str) -> Vec<(String, String)> {
    line.split("  ")
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .filter_map(|c| {
            let (k, v) = c.split_once(':')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

/// `get switch physical-port`: a `== [ port8 ]` line, then
/// `name: port8    link-status: up (1000Mbps full-duplex)   status: up`.
/// `link-status` is the link, with its speed and duplex while it is up;
/// `status` is the administrative state, which the CPU port `internal`
/// does not print. One interface row per port.
pub fn physical_ports(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let cells = cells(line);
        let Some((_, name)) = cells.iter().find(|(k, _)| k == "name") else {
            continue;
        };
        let mut m = Map::new();
        m.insert("interface".into(), json!(name));
        for (k, v) in &cells {
            match k.as_str() {
                "link-status" => {
                    let state = v.split_whitespace().next().unwrap_or("");
                    m.insert("oper_status".into(), json!(state));
                    if let Some(inner) = v
                        .split_once('(')
                        .and_then(|(_, r)| r.split(')').next())
                    {
                        let mut w = inner.split_whitespace();
                        if let Some(speed) = w.next() {
                            m.insert("speed".into(), json!(speed.trim_end_matches("Mbps")));
                        }
                        if let Some(duplex) = w.next() {
                            m.insert("duplex".into(), json!(duplex.trim_end_matches("-duplex")));
                        }
                    }
                }
                "status" => {
                    m.insert("admin_status".into(), json!(v));
                }
                _ => {}
            }
        }
        out.push(Value::Object(m));
    }
    out
}

/// The `edit` entries of a `config …` block and their own `set` lines,
/// in order; the settings of a block nested inside an entry are left out.
fn edits(raw: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut out: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut depth = 0usize;
    let mut open = false;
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
        if depth != 1 {
            continue;
        }
        if let Some(name) = t.strip_prefix("edit ") {
            out.push((name.trim().trim_matches('"').to_string(), Vec::new()));
            open = true;
        } else if t == "next" {
            open = false;
        } else if let (true, Some(set)) = (open, t.strip_prefix("set ")) {
            let (k, v) = set.split_once(' ').unwrap_or((set, ""));
            let v = v
                .split_whitespace()
                .map(|w| w.trim_matches('"'))
                .collect::<Vec<_>>()
                .join(" ");
            if let Some(last) = out.last_mut() {
                last.1.push((k.to_string(), v));
            }
        }
    }
    out
}

/// `show switch interface`: the switch ports' configuration. `show` prints
/// only what differs from the default, so a port with no `native-vlan` is
/// on VLAN 1 and one with no `allowed-vlans` carries its native VLAN alone.
/// An interface row per port (native VLAN, access or trunk, its SNMP
/// ifIndex, which a neighbour may name it by) and a trunk row per port
/// that carries more VLANs than its native one.
pub fn switch_interfaces(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for (name, sets) in edits(raw) {
        let get = |k: &str| {
            sets.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        };
        let native = get("native-vlan").unwrap_or("1");
        let allowed = get("allowed-vlans").or(get("untagged-vlans"));
        let mut row = json!({
            "_table": "interface",
            "interface": name,
            "native_vlan": native,
            "mode": if allowed.is_some() { "trunk" } else { "access" },
        });
        if let Some(index) = get("snmp-index") {
            row["snmp_index"] = json!(index);
        }
        if let Some(stp) = get("stp-state") {
            row["stp_state"] = json!(stp);
        }
        out.push(row);
        if let Some(allowed) = get("allowed-vlans") {
            let mut trunk = json!({
                "_table": "trunk",
                "interface": name,
                "native_vlan": native,
                "allowed_vlans": allowed.replace(' ', ","),
            });
            if let Some(untagged) = get("untagged-vlans") {
                trunk["untagged_vlans"] = json!(untagged.replace(' ', ","));
            }
            out.push(trunk);
        }
    }
    out
}

/// `show switch vlan`: the VLANs configured, unsorted, each with its
/// description where it has one. VLAN 1 is the default and `show` leaves
/// it out, though every port without a `native-vlan` is on it, so it is
/// added. `diagnose switch vlan list` is no substitute: it prints every VLAN
/// a port allowing `1-4094` may carry, all 4,094 of them.
pub fn vlans(raw: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let entries = edits(raw);
    if entries.is_empty() {
        return out;
    }
    if !entries.iter().any(|(id, _)| id == "1") {
        out.push(json!({"vlan_id": "1"}));
    }
    for (id, sets) in entries {
        let mut row = json!({"vlan_id": id});
        if let Some((_, d)) = sets.iter().find(|(k, _)| k == "description") {
            row["name"] = json!(d);
        }
        out.push(row);
    }
    out
}

/// `aabbccddeeff` as `aa:bb:cc:dd:ee:ff`; anything else unchanged.
fn colons(mac: &str) -> String {
    let m = mac.trim().trim_end_matches(',');
    if m.len() == 12 && m.chars().all(|c| c.is_ascii_hexdigit()) {
        m.as_bytes()
            .chunks(2)
            .map(|c| String::from_utf8_lossy(c).to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join(":")
    } else {
        m.to_string()
    }
}

/// The word after `label` in a comma-separated line
/// (`Root           MAC 025e00000001, Priority 32768, Path Cost 20004`).
fn after<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    let rest = line.split(label).nth(1)?;
    rest.split([',', ' ']).find(|w| !w.is_empty())
}

/// `diagnose stp instance list`: per MST instance its configuration
/// (`Priority`, `VLANs`, `Bridge MAC`), the root it reaches (`Root  MAC …`,
/// on the common instance only; an instance without one has its regional
/// root as root) and the root port, then a port table: name, speed, cost,
/// priority, role, state, and on instance 0 a hello time, then flags.
/// Bridge MACs are printed without separators. A row per port and
/// instance, carrying the instance's root.
pub fn stp_instances(raw: &str) -> Vec<Value> {
    #[derive(Default)]
    struct Instance {
        id: String,
        priority: Option<String>,
        vlans: Option<String>,
        bridge_mac: Option<String>,
        root_mac: Option<String>,
        root_priority: Option<String>,
        root_cost: Option<String>,
        regional_root: Option<String>,
        root_port: Option<String>,
        ports: Vec<Vec<String>>,
    }
    let mut instances: Vec<Instance> = Vec::new();
    let mut in_ports = false;
    for line in raw.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Instance ID ") {
            instances.push(Instance {
                id: rest.split_whitespace().next().unwrap_or("").to_string(),
                ..Default::default()
            });
            in_ports = false;
            continue;
        }
        let Some(inst) = instances.last_mut() else {
            continue;
        };
        if t.starts_with("____") {
            in_ports = true;
            continue;
        }
        if in_ports {
            if t.is_empty() {
                continue;
            }
            if t.starts_with("Flags:") {
                in_ports = false;
                continue;
            }
            let w: Vec<String> = t.split_whitespace().map(str::to_string).collect();
            if w.len() >= 6 {
                inst.ports.push(w);
            }
            continue;
        }
        if let Some(rest) = t.strip_prefix("Config ") {
            inst.priority = after(rest, "Priority").map(str::to_string);
            inst.vlans = after(rest, "VLANs").map(str::to_string);
        } else if t.starts_with("Bridge MAC") {
            inst.bridge_mac = after(t, "Bridge MAC").map(colons);
        } else if let Some(rest) = t.strip_prefix("Regional Root") {
            inst.regional_root = after(rest, "MAC").map(colons);
            if let Some(p) = after(rest, "Root Port") {
                inst.root_port = Some(p.to_string());
            }
        } else if let Some(rest) = t.strip_prefix("Root ") {
            inst.root_mac = after(rest, "MAC").map(colons);
            inst.root_priority = after(rest, "Priority").map(str::to_string);
            inst.root_cost = after(rest, "Path Cost").map(str::to_string);
            if let Some(p) = after(rest, "Root Port") {
                inst.root_port = Some(p.to_string());
            }
        }
    }
    let mut out = Vec::new();
    for inst in instances {
        let root = inst.root_mac.clone().or(inst.regional_root.clone());
        for p in &inst.ports {
            let mut m = Map::new();
            m.insert("instance".into(), json!(inst.id));
            m.insert("interface".into(), json!(p[0]));
            m.insert("cost".into(), json!(p[2]));
            m.insert("port_priority".into(), json!(p[3]));
            m.insert("role".into(), json!(p[4].to_ascii_lowercase()));
            m.insert("state".into(), json!(p[5].to_ascii_lowercase()));
            let pairs = [
                ("root_mac", &root),
                ("root_priority", &inst.root_priority),
                ("root_cost", &inst.root_cost),
                ("root_port", &inst.root_port),
                ("bridge_priority", &inst.priority),
                ("bridge_mac", &inst.bridge_mac),
                ("vlans", &inst.vlans),
            ];
            for (k, v) in pairs {
                if let Some(v) = v {
                    m.insert(k.into(), json!(v));
                }
            }
            out.push(Value::Object(m));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_front_panel_port_has_its_link_speed_and_admin_state() {
        let raw = "== [ port1 ]
name: port1    link-status: down   status: up
== [ port7 ]
name: port7    link-status: up (1000Mbps full-duplex)   status: up
== [ port9 ]
name: port9    link-status: up (100Mbps half-duplex)   status: down
== [ internal ]
name: internal    link-status: up (1000Mbps full-duplex)
";
        assert_eq!(
            physical_ports(raw),
            vec![
                json!({"interface": "port1", "oper_status": "down", "admin_status": "up"}),
                json!({"interface": "port7", "oper_status": "up", "speed": "1000", "duplex": "full", "admin_status": "up"}),
                json!({"interface": "port9", "oper_status": "up", "speed": "100", "duplex": "half", "admin_status": "down"}),
                json!({"interface": "internal", "oper_status": "up", "speed": "1000", "duplex": "full"}),
            ]
        );
    }

    #[test]
    fn a_port_s_vlans_follow_the_defaults_show_leaves_out() {
        let raw = "config switch interface
    edit \"port1\"
        set allowed-vlans 1-4094
        set dhcp-snooping trusted
        set stp-state disabled
        set edge-port disabled
        set snmp-index 1
    next
    edit \"port2\"
        set native-vlan 310
        set dhcp-snooping trusted
        set stp-state disabled
        set edge-port disabled
        set snmp-index 2
    next
    edit \"port6\"
        set snmp-index 6
    next
    edit \"internal\"
        set allowed-vlans 1-4094
        set stp-state disabled
        set snmp-index 29
    next
end
";
        assert_eq!(
            switch_interfaces(raw),
            vec![
                json!({"_table": "interface", "interface": "port1", "native_vlan": "1", "mode": "trunk", "snmp_index": "1", "stp_state": "disabled"}),
                json!({"_table": "trunk", "interface": "port1", "native_vlan": "1", "allowed_vlans": "1-4094"}),
                json!({"_table": "interface", "interface": "port2", "native_vlan": "310", "mode": "access", "snmp_index": "2", "stp_state": "disabled"}),
                json!({"_table": "interface", "interface": "port6", "native_vlan": "1", "mode": "access", "snmp_index": "6"}),
                json!({"_table": "interface", "interface": "internal", "native_vlan": "1", "mode": "trunk", "snmp_index": "29", "stp_state": "disabled"}),
                json!({"_table": "trunk", "interface": "internal", "native_vlan": "1", "allowed_vlans": "1-4094"}),
            ]
        );
    }

    #[test]
    fn the_configured_vlans_with_vlan_1_which_show_leaves_out() {
        let raw = "config switch vlan
    edit 310
        set description \"Office\"
    next
    edit 12
        set description \"Cameras\"
    next
    edit 1400
    next
end
";
        assert_eq!(
            vlans(raw),
            vec![
                json!({"vlan_id": "1"}),
                json!({"vlan_id": "310", "name": "Office"}),
                json!({"vlan_id": "12", "name": "Cameras"}),
                json!({"vlan_id": "1400"}),
            ]
        );
        assert!(vlans("").is_empty());
    }

    #[test]
    fn each_port_s_role_with_its_instance_s_root() {
        let raw = "
MST Instance Information, primary-Channel:

Instance ID 0 (CST)
  Config         Priority 32768
                 Bridge MAC 02a0c1000101, MD5 Digest 00000000000000000000000000000000

  Root           MAC 02a0c1000201, Priority 32768, Path Cost 20004, Remaining Hops 20

  Regional Root  MAC 02a0c1000101, Priority 32768, Path Cost 0, Root Port port8

  Active Times   Forward Time 15, Max Age 20, Remaining Hops 20

  TCN Events     Triggered 1 (15d 9h 46m 7s ago), Received 6 (5d 22h 58m 24s ago)

  Port               Speed   Cost       Priority   Role         State        HelloTime  Flags
  ________________   ______  _________  _________  ___________  __________   _________  _______________

  port1              -       200000000  128        DISABLED     DISCARDING   2
  port8              1G      20000      128        ROOT         FORWARDING   2          EN
  port13             1G      20000      128        DESIGNATED   FORWARDING   2          EN ED

  Flags: EN(STP enable), ED(Edge), LP(Loop Protection Triggered)
  RG(Root Guard Triggered), BG(BPDU Guard Triggered), IC(PVST Port Inconsistent)
  MV(PVST Port Vlan Mismatch)

Instance ID 15
  Config         Priority 32768 , VLANs 4094
                 Bridge MAC 02a0c1000101
  Regional Root  MAC 02a0c1000101, Priority 32768, Path Cost 0
                 (This bridge is the regional root)

  TCN Events     Triggered 0 (15d 9h 46m 10s ago), Received 0 (15d 9h 46m 10s ago)

  Port               Speed   Cost       Priority   Role         State        Flags
  ________________   ______  _________  _________  ___________  __________   _______________

  internal           1G      20000      128        DESIGNATED   FORWARDING   ED
";
        let rows = stp_instances(raw);
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[1],
            json!({"instance": "0", "interface": "port8", "cost": "20000", "port_priority": "128",
                   "role": "root", "state": "forwarding", "root_mac": "02:a0:c1:00:02:01",
                   "root_priority": "32768", "root_cost": "20004", "root_port": "port8",
                   "bridge_priority": "32768", "bridge_mac": "02:a0:c1:00:01:01"})
        );
        assert_eq!(
            rows[3],
            json!({"instance": "15", "interface": "internal", "cost": "20000", "port_priority": "128",
                   "role": "designated", "state": "forwarding", "root_mac": "02:a0:c1:00:01:01",
                   "bridge_priority": "32768", "bridge_mac": "02:a0:c1:00:01:01", "vlans": "4094"})
        );
    }
}
