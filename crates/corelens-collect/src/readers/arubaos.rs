//! Aruba's two command lines that are not AOS-CX: ArubaOS on a mobility
//! controller (`show version`, `show vlan`, `show ip route`), and
//! ArubaOS-Switch, once ProCurve (`show version`, `show modules`, `show
//! name`, its VLANs by port, spanning tree and routing neighbours).
//!
//! **Built from Aruba's documentation** (the ArubaOS CLI reference and the
//! ArubaOS-Switch management guides), not met on a controller here.
//! ntc-templates' templates called `aruba_os_show_version` and
//! `aruba_os_show_vlan` read an ArubaOS-Switch's layouts, and its
//! `hp_procurve_show_version` an access point's.

use serde_json::{json, Map, Value};

use super::text::{cells, is_rule, starts};

/// A mobility controller's `show version`: `ArubaOS (MODEL: 7030), Version
/// 8.10.0.10`. The model in brackets is short of what `show inventory`
/// names, which is where the model is read; a virtual controller or an
/// access point has no such inventory, so it is kept as `model_code`.
pub fn controller_version(raw: &str) -> Vec<Value> {
    let Some(release) = corelens_discover::release::release_in(raw) else {
        return Vec::new();
    };
    let mut m = Map::new();
    m.insert("os_version".into(), json!(release));
    if let Some(model) = corelens_discover::wlc::aruba_model_of(raw) {
        m.insert("model_code".into(), json!(model));
    }
    let uptime = raw
        .lines()
        .find_map(|l| l.split_once(" uptime is ").map(|(_, u)| u.trim()));
    if let Some(u) = uptime {
        m.insert("uptime".into(), json!(u));
    }
    vec![Value::Object(m)]
}

/// A mobility controller's `show vlan`: `VLAN  Description  Ports  AAA
/// Profile  Option-82` under a rule.
pub fn controller_vlan(raw: &str) -> Vec<Value> {
    let lines: Vec<&str> = raw.lines().collect();
    let Some((h, st)) = lines.iter().enumerate().find_map(|(i, l)| {
        starts(l, &["VLAN", "Description", "Ports", "AAA Profile"]).map(|st| (i, st))
    }) else {
        return Vec::new();
    };
    lines[h + 1..]
        .iter()
        .filter(|l| !is_rule(l))
        .filter_map(|l| {
            let c = cells(l, &st);
            c[0].parse::<u16>().ok()?;
            Some(json!({"vlan_id": c[0], "name": c[1], "ports": c[2]}))
        })
        .collect()
}

/// A mobility controller's `show ip route`: `S*    0.0.0.0/0  [1/0] via
/// 192.0.2.1*` and `C    192.0.2.0/24 is directly connected, VLAN99`. The
/// interface is written as `show ip interface brief` writes it.
pub fn controller_route(raw: &str) -> Vec<Value> {
    raw.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let code = words.next()?;
            let prefix = words.next()?;
            let (ip, len) = prefix.split_once('/')?;
            ip.parse::<std::net::IpAddr>().ok()?;
            len.parse::<u8>().ok()?;
            let mut m = Map::new();
            m.insert("prefix".into(), json!(prefix));
            m.insert(
                "protocol".into(),
                json!(match code.trim_end_matches('*').chars().next()? {
                    'C' => "connected",
                    'S' => "static",
                    'O' => "ospf",
                    'R' => "rip",
                    'D' => "dhcp",
                    'P' => "pppoe",
                    'I' | 'V' => "overlay",
                    'M' => "connected",
                    _ => return None,
                }),
            );
            let rest: Vec<&str> = words.collect();
            if let Some((ad, metric)) = rest
                .first()
                .and_then(|w| w.strip_prefix('[')?.strip_suffix(']')?.split_once('/'))
            {
                m.insert("ad".into(), json!(ad));
                m.insert("metric".into(), json!(metric));
            }
            let after = |word: &str| {
                rest.iter()
                    .position(|w| w.trim_end_matches(',') == word)
                    .and_then(|i| rest.get(i + 1))
                    .map(|w| w.trim_end_matches(['*', ',']))
            };
            if let Some(hop) = after("via").filter(|h| h.parse::<std::net::IpAddr>().is_ok()) {
                m.insert("next_hop".into(), json!(hop));
            }
            if let Some(out) = after("connected") {
                let vlan = out
                    .strip_prefix("VLAN")
                    .filter(|n| n.parse::<u16>().is_ok());
                m.insert(
                    "interface".into(),
                    json!(vlan.map_or(out.to_string(), |n| format!("vlan {n}"))),
                );
            }
            Some(Value::Object(m))
        })
        .collect()
}

/// ArubaOS-Switch's `show version`: an image stamp, and under it the
/// release alone on its line. It names no model.
pub fn switch_version(raw: &str) -> Vec<Value> {
    corelens_discover::release::release_in(raw)
        .map(|r| json!({"os_version": r}))
        .into_iter()
        .collect()
}

/// ArubaOS-Switch's `show modules`: the chassis's model and serial number.
/// The modules in a chassis's slots, listed under it, are parts.
pub fn switch_modules(raw: &str) -> Vec<Value> {
    let Some(model) = corelens_discover::arubasw::model_in_modules(raw) else {
        return Vec::new();
    };
    let mut m = Map::new();
    m.insert("model".into(), json!(model));
    let serial = raw
        .lines()
        .find(|l| l.trim().starts_with("Chassis:"))
        .and_then(|l| l.split_once("Serial Number:"))
        .and_then(|(_, s)| s.split_whitespace().next());
    if let Some(s) = serial {
        m.insert("serial".into(), json!(s));
    }
    vec![Value::Object(m)]
}

/// ArubaOS-Switch's `show name`: each port somebody named, with the name.
pub fn switch_port_names(raw: &str) -> Vec<Value> {
    let lines: Vec<&str> = raw.lines().collect();
    let Some((h, st)) = lines
        .iter()
        .enumerate()
        .find_map(|(i, l)| starts(l, &["Port", "Type", "Name"]).map(|st| (i, st)))
    else {
        return Vec::new();
    };
    lines[h + 1..]
        .iter()
        .filter(|l| !is_rule(l) && !l.trim().is_empty())
        .filter_map(|l| {
            let c = cells(l, &st);
            (!c[0].is_empty() && !c[2].is_empty())
                .then(|| json!({"interface": c[0], "description": c[2]}))
        })
        .collect()
}

/// ArubaOS-Switch's `show vlans ports all detail`: for each port (`Status
/// and Counters - VLAN Information - for ports 1`) the VLANs it is in and
/// how, `Mode` being `Untagged` or `Tagged`. Each VLAN is a row of the
/// VLANs, once, and each port one of the interfaces: its untagged VLAN,
/// and a trunk with the VLANs it carries where one of those is tagged. A
/// port with an untagged VLAN whose only tagged ones are voice VLANs
/// (`Voice` says `Yes`) is a desk port with a phone on it, an access port
/// as other makers write it. A block for a range of ports (`1-52`) is no
/// one port's.
pub fn switch_port_vlans(raw: &str) -> Vec<Value> {
    let mut vlans: std::collections::BTreeMap<u16, Value> = Default::default();
    struct Port {
        name: String,
        untagged: Option<String>,
        /// Each tagged VLAN, and whether it is a voice VLAN.
        tagged: Vec<(String, bool)>,
    }
    let mut ports: Vec<Port> = Vec::new();
    let mut st: Option<Vec<usize>> = None;
    for line in raw.lines() {
        if let Some((_, port)) = line.split_once("VLAN Information - for port") {
            let port = port.trim_start_matches('s').trim();
            ports.push(Port {
                name: port.to_string(),
                untagged: None,
                tagged: Vec::new(),
            });
            st = None;
            continue;
        }
        if let Some(found) = starts(
            line,
            &["VLAN ID", "Name", "|", "Status", "Voice", "Jumbo", "Mode"],
        ) {
            st = Some(found);
            continue;
        }
        let Some(st) = &st else { continue };
        let c = cells(line, st);
        let Ok(id) = c[0].parse::<u16>() else {
            continue;
        };
        vlans
            .entry(id)
            .or_insert_with(|| json!({"_table": "vlan", "vlan_id": c[0], "name": c[1], "status": c[3], "voice": c[4]}));
        if let Some(port) = ports.last_mut() {
            if c[6].eq_ignore_ascii_case("untagged") {
                port.untagged = Some(c[0].clone());
            } else if c[6].eq_ignore_ascii_case("tagged") {
                port.tagged
                    .push((c[0].clone(), c[4].eq_ignore_ascii_case("yes")));
            }
        }
    }
    let one_port = |p: &str| !p.is_empty() && !p.contains(['-', ',', ' ']);
    let mut out: Vec<Value> = vlans.into_values().collect();
    for Port {
        name,
        untagged,
        tagged,
    } in ports
    {
        if !one_port(&name) || (untagged.is_none() && tagged.is_empty()) {
            continue;
        }
        let desk = untagged.is_some() && tagged.iter().all(|(_, voice)| *voice);
        let tagged: Vec<String> = tagged.into_iter().map(|(v, _)| v).collect();
        let mut m = Map::new();
        m.insert("_table".into(), json!("interface"));
        m.insert("interface".into(), json!(name));
        m.insert("mode".into(), json!(if desk { "access" } else { "trunk" }));
        // What a trunk carries is its own VLAN and the tagged ones.
        let carried: Vec<String> = untagged.iter().chain(&tagged).cloned().collect();
        if let Some(v) = untagged {
            m.insert("vlan".into(), json!(v));
        }
        if desk && !tagged.is_empty() {
            m.insert("voice_vlan".into(), json!(tagged.join(",")));
        } else if !desk {
            m.insert("trunk_vlans".into(), json!(carried.join(",")));
        }
        out.push(Value::Object(m));
    }
    out
}

/// ArubaOS-Switch's `show ip ospf neighbor`: under `Router ID  Pri  IP
/// Address  NbIfState  State …` a line for each neighbour. `NbIfState` is
/// the part the neighbour plays (`DR`), `State` how far the adjacency is.
pub fn switch_ospf_neighbor(raw: &str) -> Vec<Value> {
    table_rows(
        raw,
        &["Router ID", "Pri", "IP Address", "NbIfState", "State", ""],
        |c| json!({"neighbor_id": c[0], "priority": c[1], "neighbor_ip": c[2], "role": c[3], "state": c[4]}),
    )
}

/// ArubaOS-Switch's `show ip bgp summary`: under `Peer Information`, a line
/// for each peer with its address, the two autonomous systems and its state.
pub fn switch_bgp_summary(raw: &str) -> Vec<Value> {
    table_rows(
        raw,
        &["Remote Address", "Remote-AS", "Local-AS", "State", "Admin"],
        |c| json!({"neighbor_ip": c[0], "remote_as": c[1], "local_as": c[2], "state": c[3]}),
    )
}

/// The lines under a heading of these columns whose first cell is an
/// address, each as `row` writes it. An empty name ends the last column at
/// the next gap in the heading.
fn table_rows(raw: &str, names: &[&str], row: impl Fn(&[String]) -> Value) -> Vec<Value> {
    let named: Vec<&str> = names.iter().copied().filter(|n| !n.is_empty()).collect();
    let mut st: Option<Vec<usize>> = None;
    let mut out = Vec::new();
    for line in raw.lines() {
        if let Some(mut found) = starts(line, &named) {
            if named.len() < names.len() {
                // Where the column after the last named one starts.
                let from = found[found.len() - 1] + named[named.len() - 1].len();
                let gap = line[from..].len() - line[from..].trim_start().len();
                found.push(from + gap);
            }
            st = Some(found);
            continue;
        }
        let Some(st) = &st else { continue };
        let c = cells(line, st);
        if c[0].parse::<std::net::IpAddr>().is_ok() {
            out.push(row(&c));
        }
    }
    out
}

/// ArubaOS-Switch's `show spanning-tree`: the switch's own bridge and the
/// root's beside their labels, then a line for each port: its type, cost,
/// priority and state and the designated bridge it hears. The port named
/// as the root port is the way to the root; one that hears another bridge
/// and is not that port is the spare way there.
pub fn switch_spanning_tree(raw: &str) -> Vec<Value> {
    let labelled = |label: &str| {
        raw.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            (k.split_whitespace().collect::<Vec<_>>().join(" ") == label && !v.trim().is_empty())
                .then(|| v.trim().to_string())
        })
    };
    let bridge = labelled("Switch MAC Address");
    let priority = labelled("Switch Priority");
    let root = labelled("CST Root MAC Address");
    let root_port = labelled("CST Root Port");
    let mut out = Vec::new();
    for line in raw.lines() {
        // `49    SFP+SR    | 2000      128  Forwarding | 02aa61-000301 2 Yes No`
        let columns: Vec<&str> = line.split('|').collect();
        let [port, state, heard] = columns[..] else {
            continue;
        };
        let state: Vec<&str> = state.split_whitespace().collect();
        let (Some(port), [cost, prio, state]) = (port.split_whitespace().next(), &state[..]) else {
            continue;
        };
        if prio.parse::<u16>().is_err() || state.eq_ignore_ascii_case("disabled") {
            continue;
        }
        let designated = heard
            .split_whitespace()
            .next()
            .filter(|m| corelens_discover::arp::normalise_mac(m).is_some());
        let mut m = Map::new();
        m.insert("instance".into(), json!("CST"));
        m.insert("interface".into(), json!(port));
        m.insert("cost".into(), json!(cost));
        m.insert("state".into(), json!(state.to_ascii_lowercase()));
        if let Some(d) = designated {
            m.insert(
                "role".into(),
                json!(if root_port.as_deref() == Some(port) {
                    "root"
                } else if bridge.as_deref() == Some(d) {
                    "designated"
                } else {
                    "alternate"
                }),
            );
            m.insert("designated_bridge_mac".into(), json!(d));
        }
        for (key, value) in [
            ("bridge_mac", &bridge),
            ("bridge_priority", &priority),
            ("root_mac", &root),
        ] {
            if let Some(v) = value {
                m.insert(key.into(), json!(v));
            }
        }
        out.push(Value::Object(m));
    }
    out
}

#[cfg(test)]
mod tests {
    //! Layouts from Aruba's guides, invented names, documentation addresses.
    use super::*;

    #[test]
    fn a_controller_says_its_release_vlans_and_routes() {
        assert_eq!(
            controller_version("Aruba Operating System Software.\nArubaOS (MODEL: 7030), Version 8.10.0.10\nWebsite: http://www.arubanetworks.com\nCompiled on 2024-02-14 at 10:12:11 UTC (build 88573) by jenkins\n\nROM: System Bootstrap, Version CPBoot 1.2.1.0 (build 72911)\n\nSwitch uptime is 3 days 4 hours 21 minutes 7 seconds\n"),
            vec![
                json!({"os_version": "8.10.0.10", "model_code": "7030", "uptime": "3 days 4 hours 21 minutes 7 seconds"})
            ]
        );
        let vlans = controller_vlan("\nVLAN CONFIGURATION\n------------------\nVLAN  Description  Ports                AAA Profile  Option-82\n----  -----------  -----                -----------  ---------\n1     Default      GE0/0/1-0/0/7        N/A          Disabled\n30    WIRELESS     GE0/0/0              N/A          Disabled\n");
        assert_eq!(
            vlans,
            vec![
                json!({"vlan_id": "1", "name": "Default", "ports": "GE0/0/1-0/0/7"}),
                json!({"vlan_id": "30", "name": "WIRELESS", "ports": "GE0/0/0"}),
            ]
        );
        let routes = controller_route("\nCodes: C - connected, O - OSPF, R - RIP, S - static\n       M - mgmt, U - route usable, * - candidate default, V - RAPNG VPN/Branch, I - Ike-overlay\n\nGateway of last resort is 192.0.2.1 to network 0.0.0.0 at cost 1\nS*    0.0.0.0/0  [1/0] via 192.0.2.1*\nC    192.0.2.0/24 is directly connected, VLAN99\n");
        assert_eq!(
            routes,
            vec![
                json!({"prefix": "0.0.0.0/0", "protocol": "static", "ad": "1", "metric": "0", "next_hop": "192.0.2.1"}),
                json!({"prefix": "192.0.2.0/24", "protocol": "connected", "interface": "vlan 99"}),
            ]
        );
    }

    #[test]
    fn each_port_says_which_vlans_it_carries_and_how() {
        let raw = " Status and Counters - VLAN Information - for ports 1\n\n  VLAN ID Name                 | Status     Voice Jumbo Mode\n  ------- -------------------- + ---------- ----- ----- --------\n  10      USERS                | Port-based No    No    Untagged\n  20      VOICE                | Port-based Yes   No    Tagged\n\n Status and Counters - VLAN Information - for ports 49\n\n  VLAN ID Name                 | Status     Voice Jumbo Mode\n  ------- -------------------- + ---------- ----- ----- --------\n  10      USERS                | Port-based No    No    Tagged\n  20      VOICE                | Port-based Yes   No    Tagged\n  99      MGMT                 | Port-based No    No    Untagged\n\n Status and Counters - VLAN Information - for ports 2\n\n  VLAN ID Name                 | Status     Voice Jumbo Mode\n  ------- -------------------- + ---------- ----- ----- --------\n  10      USERS                | Port-based No    No    Untagged\n";
        assert_eq!(
            switch_port_vlans(raw),
            vec![
                json!({"_table": "vlan", "vlan_id": "10", "name": "USERS", "status": "Port-based", "voice": "No"}),
                json!({"_table": "vlan", "vlan_id": "20", "name": "VOICE", "status": "Port-based", "voice": "Yes"}),
                json!({"_table": "vlan", "vlan_id": "99", "name": "MGMT", "status": "Port-based", "voice": "No"}),
                // A computer behind a phone; the way to the core.
                json!({"_table": "interface", "interface": "1", "mode": "access", "vlan": "10", "voice_vlan": "20"}),
                json!({"_table": "interface", "interface": "49", "mode": "trunk", "vlan": "99", "trunk_vlans": "99,10,20"}),
                json!({"_table": "interface", "interface": "2", "mode": "access", "vlan": "10"}),
            ]
        );
    }

    #[test]
    fn a_routing_neighbour_has_its_address_and_state() {
        assert_eq!(
            switch_ospf_neighbor("\n OSPF Neighbor Information\n\n                                                            Rxmt        Helper\n  Router ID       Pri IP Address      NbIfState State       QLen Events Status\n  --------------- --- --------------- --------- --------    ---- ------ ------\n  192.0.2.34      1   198.51.100.2    DR        FULL        0    6      None\n  192.0.2.38      1   198.51.100.6              2WAY        0    2      None\n"),
            vec![
                json!({"neighbor_id": "192.0.2.34", "priority": "1", "neighbor_ip": "198.51.100.2", "role": "DR", "state": "FULL"}),
                json!({"neighbor_id": "192.0.2.38", "priority": "1", "neighbor_ip": "198.51.100.6", "role": "", "state": "2WAY"}),
            ]
        );
        assert_eq!(
            switch_bgp_summary("\n Peer Information\n\n  Remote Address  Remote-AS Local-AS State         Admin Status\n  --------------- --------- -------- ------------- ------------\n  192.0.2.138     64501     64500    Established   Start\n  192.0.2.142     64502     64500    Idle          Stop\n"),
            vec![
                json!({"neighbor_ip": "192.0.2.138", "remote_as": "64501", "local_as": "64500", "state": "Established"}),
                json!({"neighbor_ip": "192.0.2.142", "remote_as": "64502", "local_as": "64500", "state": "Idle"}),
            ]
        );
    }

    #[test]
    fn each_port_of_a_spanning_tree_hears_a_bridge() {
        let rows = switch_spanning_tree(" Multiple Spanning Tree (MST) Information\n\n  STP Enabled   : Yes\n  Switch MAC Address : 02005e-000401\n  Switch Priority    : 32768\n\n  CST Root MAC Address : 02005e-000301\n  CST Root Priority    : 4096\n  CST Root Port        : 49\n\n                  |           Prio            | Designated    Hello\n  Port  Type      | Cost      rity State      | Bridge        Time PtP Edge\n  ----- --------- + --------- ---- ---------- + ------------- ---- --- ----\n  3     100/1000T | 20000     128  Forwarding | 02005e-000401 2    Yes Yes\n  49    SFP+SR    | 2000      128  Forwarding | 02005e-000301 2    Yes No\n  50    SFP+SR    | 2000      128  Blocking   | 02005e-000301 2    Yes No\n");
        assert_eq!(rows.len(), 3, "{rows:#?}");
        assert_eq!(
            rows[1],
            json!({"instance": "CST", "interface": "49", "cost": "2000", "state": "forwarding", "role": "root", "designated_bridge_mac": "02005e-000301", "bridge_mac": "02005e-000401", "bridge_priority": "32768", "root_mac": "02005e-000301"})
        );
        assert_eq!(rows[0]["role"], "designated");
        assert_eq!(rows[2]["role"], "alternate");
    }

    #[test]
    fn a_switch_says_its_release_model_and_port_names() {
        assert_eq!(
            switch_version("Image stamp:    /ws/build/code/build/lvm(rel)\n                Mar 10 2025 10:26:52\n                WC.16.11.0021\n                3055\nBoot Image:     Primary\n\nBoot ROM Version:    WC.16.01.0010\nActive Boot ROM:     Primary\n"),
            vec![json!({"os_version": "WC.16.11.0021"})]
        );
        assert_eq!(
            switch_modules("\n Status and Counters - Module Information\n\n  Chassis: 2930F-48G-PoE+-4SFP+ JL256A         Serial Number:   FAKE0001\n"),
            vec![json!({"model": "JL256A 2930F-48G-PoE+-4SFP+", "serial": "FAKE0001"})]
        );
        assert_eq!(
            switch_port_names("\n Port Names\n\n  Port  Type      Name\n  ----- --------- ------------------------------\n  3     100/1000T Desk 1.03\n  49    SFP+SR    to core\n"),
            vec![
                json!({"interface": "3", "description": "Desk 1.03"}),
                json!({"interface": "49", "description": "to core"}),
            ]
        );
    }
}
