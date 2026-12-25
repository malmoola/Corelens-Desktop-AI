//! Cisco output no ntc template reads: IOS-XR's `show cef ipv4`, the ASA's
//! `show asp table routing`, IOS's `show interfaces trunk`, and a Catalyst
//! 9800 controller's `show wireless client summary`.
//!
//! **Built from Cisco's command references** — the layouts are the
//! documentation's, `verified: docs` until a capture.

use serde_json::{json, Value};

use super::text::{cells, starts};

/// The device's host name from its configuration's `hostname <name>` line,
/// as IOS XR's `show running-config hostname` prints it (its `show version`
/// has none). One row, or none where no such line is there. Read from the
/// IOS XR command reference; not yet checked against a capture.
pub fn config_hostname(raw: &str) -> Vec<Value> {
    raw.lines()
        .filter_map(|l| l.trim_end().strip_prefix("hostname "))
        .map(str::trim)
        .find(|h| !h.is_empty() && !h.contains(char::is_whitespace))
        .map(|h| vec![serde_json::json!({ "hostname": h })])
        .unwrap_or_default()
}

/// IOS-XR `show cef [vrf <name>] ipv4`: `Prefix  Next Hop  Interface`, an
/// equal-cost route's further hops on their own lines with the prefix
/// column empty; `attached`, `receive`, `broadcast` and `drop` in the Next
/// Hop column.
pub fn iosxr_cef(raw: &str) -> Vec<Value> {
    let lines: Vec<&str> = raw.lines().collect();
    let Some(h) = lines
        .iter()
        .position(|l| l.starts_with("Prefix") && l.contains("Next Hop"))
    else {
        return Vec::new();
    };
    let Some(st) = starts(lines[h], &["Prefix", "Next Hop", "Interface"]) else {
        return Vec::new();
    };
    let mut out: Vec<Value> = Vec::new();
    for line in &lines[h + 1..] {
        let t = line.trim();
        if t.is_empty() || t.starts_with('-') || t.contains('#') {
            continue;
        }
        let c = cells(line, &st);
        if c[0].is_empty() {
            // A further next hop of the prefix above.
            if let Some(last) = out.last_mut() {
                if !c[1].is_empty() {
                    let nh = last["next_hop"].as_str().unwrap_or("").to_string();
                    last["next_hop"] = json!(if nh.is_empty() {
                        c[1].clone()
                    } else {
                        format!("{nh}, {}", c[1])
                    });
                }
                if !c[2].is_empty() {
                    let i = last["interface"].as_str().unwrap_or("").to_string();
                    last["interface"] = json!(if i.is_empty() {
                        c[2].clone()
                    } else {
                        format!("{i}, {}", c[2])
                    });
                }
            }
            continue;
        }
        if !c[0].contains('/') {
            continue;
        }
        let mut row = json!({"prefix": c[0], "next_hop": c[1]});
        if !c[2].is_empty() {
            row["interface"] = json!(c[2]);
        }
        out.push(row);
    }
    out
}

/// ASA `show asp table routing`: the `in` rows are what the data path
/// forwards by — `in  10.0.0.0  255.255.255.0  inside`, `in  0.0.0.0
/// 0.0.0.0  via 192.0.2.1, outside`, and `identity` for the box's own
/// addresses. The `out` rows repeat them for the return and are left out.
pub fn asa_asp_routing(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.len() < 4 || w[0] != "in" {
            continue;
        }
        let (prefix, mask) = (w[1], w[2]);
        if prefix.parse::<std::net::Ipv4Addr>().is_err() {
            continue;
        }
        let rest = w[3..].join(" ");
        let mut row = json!({"prefix": prefix, "mask": mask});
        if let Some(r) = rest.strip_prefix("via ") {
            let (nh, iface) = r.split_once(',').unwrap_or((r, ""));
            row["next_hop"] = json!(nh.trim());
            if !iface.trim().is_empty() {
                row["interface"] = json!(iface.trim());
            }
        } else if rest == "identity" {
            row["next_hop"] = json!("identity");
        } else {
            row["next_hop"] = json!("attached");
            row["interface"] = json!(rest);
        }
        out.push(row);
    }
    out
}

/// `show ip policy`, IOS and NX-OS: which route-map each interface applies to
/// the packets that arrive on it, and, as `local`, the one the device applies
/// to its own. The row says no route: `applies` is the route-map, whose
/// entries `show route-map` gives.
///
/// IOS lists an interface and a route-map (IP Routing:
/// Protocol-Independent Command Reference); NX-OS adds a status and a VRF
/// (Nexus 9000 Unicast Routing Configuration Guide), and a policy that is not
/// active steers nothing. A table read whole with none active in it is a row
/// saying that none is applied, which is not the same as nobody having asked.
/// From those documents' examples, not from a captured device.
pub fn ip_policy(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    // The columns after the interface and the route-map, once the heading
    // that makes this the table it is has been read.
    let mut columns: Option<Vec<String>> = None;
    let mut unread = false;
    for line in raw.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.is_empty() || line.trim().trim_matches(['-', ' ']).is_empty() {
            continue;
        }
        if w.first()
            .is_some_and(|f| f.eq_ignore_ascii_case("interface"))
        {
            let heading = w[1..]
                .join(" ")
                .to_ascii_lowercase()
                .replace("route map", "route-map");
            let mut names = heading.split_whitespace();
            if names.next() == Some("route-map") {
                columns = Some(names.map(str::to_string).collect());
            }
            continue;
        }
        let (Some(more), [interface, map, rest @ ..]) = (&columns, w.as_slice()) else {
            unread = true;
            continue;
        };
        let said = |column: &str| {
            let at = more.iter().position(|c| c == column)?;
            rest.get(at).copied().filter(|v| *v != "--")
        };
        if said("status").is_some_and(|s| !s.eq_ignore_ascii_case("active")) {
            continue;
        }
        let mut row = json!({ "in_if": interface, "seq": map, "applies": map });
        if let Some(vrf) = said("vrf-name") {
            row["vrf"] = json!(vrf);
        }
        out.push(row);
    }
    if out.is_empty() && columns.is_some() && !unread {
        out.push(json!({ "seq": "none", "applied": "nowhere" }));
    }
    out
}

#[cfg(test)]
mod tests {
    //! Layouts from the command references, invented addresses.
    use super::*;

    /// The examples of the IOS command reference and of the Nexus 9000
    /// configuration guide, with interfaces added.
    #[test]
    fn where_a_route_map_is_applied_is_read_on_ios_and_nxos() {
        let of = |raw: &str| -> Vec<(String, String)> {
            ip_policy(raw)
                .iter()
                .map(|r| {
                    let s = |k: &str| r[k].as_str().unwrap_or_default().to_string();
                    (s("in_if"), s("applies"))
                })
                .collect()
        };
        assert_eq!(
            of("Interface      Route map\r\nlocal          equal\r\nEthernet0/2    equal\r\nEthernet0/3    AAA-02/06/04-14:01:26.619-1-AppSpec (Dynamic)\r\n"),
            [
                ("local".to_string(), "equal".to_string()),
                ("Ethernet0/2".into(), "equal".into()),
                ("Ethernet0/3".into(), "AAA-02/06/04-14:01:26.619-1-AppSpec".into()),
            ]
        );
        assert_eq!(
            of("Interface        Route-map        Status  VRF-Name\nEthernet1/2      pbr-sample       Active  --\nVlan20           pbr-other        Inactive  --\n"),
            [("Ethernet1/2".to_string(), "pbr-sample".to_string())]
        );
        assert!(of("% Invalid input detected at '^' marker.\n").is_empty());
        assert!(of("").is_empty());
        // The table with nothing active in it says that none is applied; one
        // with a line that could not be read says nothing.
        for none in [
            "Interface      Route map\r\n",
            "Interface        Route-map        Status  VRF-Name\nVlan20           pbr-other        Inactive  --\n",
        ] {
            assert_eq!(
                ip_policy(none),
                [json!({ "seq": "none", "applied": "nowhere" })],
                "{none}"
            );
        }
        assert!(of("Interface      Route map\nEthernet0/2\n").is_empty());
    }

    /// IOS XR's `show running-config hostname` (from the command
    /// reference, not a capture): the time line first, then the one line.
    #[test]
    fn a_configuration_s_hostname_line_names_the_device() {
        assert_eq!(
            config_hostname("Thu Dec  4 10:15:22.481 UTC\nhostname XR-PE-1\n"),
            vec![json!({"hostname": "XR-PE-1"})]
        );
        assert!(config_hostname("Thu Dec  4 10:15:22.481 UTC\n").is_empty());
        assert!(config_hostname("% No such configuration item(s)\n").is_empty());
    }

    #[test]
    fn xr_cef_with_ecmp_attached_and_receive() {
        let raw = "Prefix              Next Hop            Interface\n------------------- ------------------- ------------------\n0.0.0.0/0           192.0.2.1           GigabitEthernet0/0/0/0\n0.0.0.0/32          broadcast\n192.0.2.0/30        attached            GigabitEthernet0/0/0/0\n192.0.2.2/32        receive             GigabitEthernet0/0/0/0\n10.1.0.0/24         192.0.2.1           GigabitEthernet0/0/0/0\n                    192.0.2.5           GigabitEthernet0/0/0/1\n224.0.0.0/4         0.0.0.0/32\n";
        let rows = iosxr_cef(raw);
        assert_eq!(rows.len(), 6, "{rows:#?}");
        assert_eq!(
            rows[0],
            json!({"prefix": "0.0.0.0/0", "next_hop": "192.0.2.1", "interface": "GigabitEthernet0/0/0/0"})
        );
        assert_eq!(
            rows[1],
            json!({"prefix": "0.0.0.0/32", "next_hop": "broadcast"})
        );
        assert_eq!(rows[2]["next_hop"], "attached");
        assert_eq!(
            rows[4],
            json!({"prefix": "10.1.0.0/24", "next_hop": "192.0.2.1, 192.0.2.5", "interface": "GigabitEthernet0/0/0/0, GigabitEthernet0/0/0/1"})
        );
    }

    /// The gateway a switch is set with is one; the next hop of a routing
    /// device's default route is not, and is in its table.
    #[test]
    fn a_default_gateway_is_only_what_a_switch_that_does_not_route_is_set_with() {
        assert_eq!(
            ios_default_gateway("Default gateway is 192.0.2.1\n\nHost               Gateway           Last Use    Total Uses  Interface\nICMP redirect cache is empty\n"),
            vec![json!({"default_gateway": "192.0.2.1"})]
        );
        for other in [
            "Routing entry for 0.0.0.0/0, supernet\n  Known via \"static\", distance 1, metric 0, candidate default path\n  Routing Descriptor Blocks:\n  * 192.0.2.1\n      Route metric is 0, traffic share count is 1\n",
            "Default gateway is not set\n\nHost               Gateway           Last Use    Total Uses  Interface\nICMP redirect cache is empty\n",
            "% Network not in table\n",
        ] {
            assert!(ios_default_gateway(other).is_empty(), "{other:?}");
        }
    }

    #[test]
    fn asa_asp_routing_keeps_the_in_rows() {
        let raw = "in   255.255.255.255 255.255.255.255 identity\nin   192.0.2.1       255.255.255.255 identity\nin   192.0.2.0       255.255.255.0   inside\nin   0.0.0.0         0.0.0.0         via 198.51.100.1, outside\nout  255.255.255.255 255.255.255.255 inside\nout  192.0.2.0       255.255.255.0   inside\nout  0.0.0.0         0.0.0.0         via 198.51.100.1, outside\n";
        let rows = asa_asp_routing(raw);
        assert_eq!(rows.len(), 4, "{rows:#?}");
        assert_eq!(
            rows[1],
            json!({"prefix": "192.0.2.1", "mask": "255.255.255.255", "next_hop": "identity"})
        );
        assert_eq!(
            rows[2],
            json!({"prefix": "192.0.2.0", "mask": "255.255.255.0", "next_hop": "attached", "interface": "inside"})
        );
        assert_eq!(
            rows[3],
            json!({"prefix": "0.0.0.0", "mask": "0.0.0.0", "next_hop": "198.51.100.1", "interface": "outside"})
        );
    }
}

/// `show ip route 0.0.0.0` on a switch that does not route: `Default
/// gateway is 192.0.2.1`, over its redirect cache. One that routes answers
/// with its default route, which is no setting of its own: that route is in
/// its table, and it is no host that sends all it has to one gateway.
pub fn ios_default_gateway(raw: &str) -> Vec<Value> {
    corelens_discover::defaultroute::stated_gateway(raw)
        .map(|ip| json!({ corelens_discover::defaultroute::STATED_GATEWAY: ip.to_string() }))
        .into_iter()
        .collect()
}

/// IOS and IOS-XE `show interfaces trunk`: four sections, each headed
/// `Port …`: mode, encapsulation, status and native VLAN; the VLANs allowed;
/// those allowed and active; those forwarding and not pruned. One row per
/// port with all four. A long VLAN list wraps onto lines that start with
/// spaces, which belong to the port above. Layout as the switches print it
/// (the simulated campus, written from the vendored IOS samples of the
/// neighbouring commands); no ntc template exists for it.
pub fn ios_interfaces_trunk(raw: &str) -> Vec<Value> {
    let mut ports: Vec<String> = Vec::new();
    let mut fields: std::collections::BTreeMap<String, serde_json::Map<String, Value>> =
        std::collections::BTreeMap::new();
    let mut section: Option<&'static str> = None;
    let mut last: Option<String> = None;
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim_end();
        if t.trim().is_empty() {
            continue;
        }
        if t.starts_with("Port ") {
            section = if t.contains("Native vlan") {
                Some("head")
            } else if t.contains("allowed and active") {
                Some("active_vlans")
            } else if t.contains("forwarding state") {
                Some("forwarding_vlans")
            } else if t.contains("allowed on trunk") {
                Some("allowed_vlans")
            } else {
                None
            };
            last = None;
            continue;
        }
        let Some(sec) = section else { continue };
        if line.starts_with(' ') || line.starts_with('\t') {
            // A wrapped VLAN list goes on with the port above.
            if let (Some(port), true) = (&last, sec != "head") {
                if let Some(Value::String(v)) = fields.get_mut(port).and_then(|f| f.get_mut(sec)) {
                    v.push_str(t.trim());
                }
            }
            continue;
        }
        let cols: Vec<&str> = t.split_whitespace().collect();
        let Some(port) = cols.first().map(|p| p.to_string()) else {
            continue;
        };
        if !fields.contains_key(&port) {
            ports.push(port.clone());
        }
        let f = fields.entry(port.clone()).or_default();
        if sec == "head" {
            f.insert("interface".into(), json!(port));
            for (i, key) in ["mode", "encapsulation", "status", "native_vlan"]
                .iter()
                .enumerate()
            {
                if let Some(v) = cols.get(i + 1) {
                    f.insert((*key).into(), json!(v));
                }
            }
        } else {
            f.insert("interface".into(), json!(port));
            f.insert(sec.into(), json!(cols.get(1).copied().unwrap_or("none")));
        }
        last = Some(port);
    }
    ports
        .into_iter()
        .filter_map(|p| fields.remove(&p))
        .map(Value::Object)
        .collect()
}

#[cfg(test)]
mod trunk_tests {
    use super::ios_interfaces_trunk;

    #[test]
    fn each_trunk_has_its_native_and_allowed_vlans_and_a_wrapped_list_is_kept_whole() {
        let raw = "\
Port        Mode             Encapsulation  Status        Native vlan
Gi1/0/1     on               802.1q         trunking      99
Po1         desirable        n-isl          trunking      1

Port        Vlans allowed on trunk
Gi1/0/1     1-4,6,8,10,12,14,16,18,20,22,24,26,28,30,32,34,36,38,40,42,44,46,48,50,
            52,54,4000-4094
Po1         10,20

Port        Vlans allowed and active in management domain
Gi1/0/1     1,10,20
Po1         10,20

Port        Vlans in spanning tree forwarding state and not pruned
Gi1/0/1     10,20
Po1         none
";
        let rows = ios_interfaces_trunk(raw);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["interface"], "Gi1/0/1");
        assert_eq!(rows[0]["native_vlan"], "99");
        assert_eq!(rows[0]["allowed_vlans"], "1-4,6,8,10,12,14,16,18,20,22,24,26,28,30,32,34,36,38,40,42,44,46,48,50,52,54,4000-4094");
        assert_eq!(rows[0]["active_vlans"], "1,10,20");
        assert_eq!(rows[1]["mode"], "desirable");
        assert_eq!(rows[1]["forwarding_vlans"], "none");
        assert!(ios_interfaces_trunk("% Invalid input detected at '^' marker.").is_empty());
    }
}

/// A Catalyst 9800's `show wireless client summary`: each client as an
/// endpoint of the access point it is associated with — its MAC, the AP's
/// name, the WLAN (`WLAN 1`), and its state, protocol and method kept
/// beside. The state may be two words (`IP Learn`), so it is read by the
/// header's columns; the protocol may run past its column, so what follows
/// the state is read by words.
pub fn iosxe_wireless_clients(raw: &str) -> Vec<Value> {
    let lines: Vec<&str> = raw.lines().collect();
    let Some(h) = lines
        .iter()
        .position(|l| l.starts_with("MAC Address") && l.contains("AP Name"))
    else {
        return Vec::new();
    };
    let Some(st) = starts(
        lines[h],
        &["MAC Address", "AP Name", "Type", "ID", "State", "Protocol"],
    ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in &lines[h + 1..] {
        let t = line.trim();
        if t.is_empty() || t.starts_with('-') {
            continue;
        }
        let c = cells(line, &st[..5]);
        let (mac, ap, kind, id) = (&c[0], &c[1], &c[2], &c[3]);
        if mac.is_empty() || ap.is_empty() {
            continue;
        }
        let state = line.get(st[4]..st[5].min(line.len())).unwrap_or("").trim();
        let rest: Vec<&str> = line
            .get(st[5].min(line.len())..)
            .unwrap_or("")
            .split_whitespace()
            .collect();
        let mut row = json!({"mac": mac, "ap_name": ap, "port": format!("{kind} {id}").trim(), "state": state, "seen_via": "wireless"});
        if let Some(p) = rest.first() {
            row["protocol"] = json!(p);
        }
        if rest.len() >= 3 {
            row["method"] = json!(rest[1..rest.len() - 1].join(" "));
            row["role"] = json!(rest[rest.len() - 1]);
        }
        out.push(row);
    }
    out
}

#[cfg(test)]
mod wireless_tests {
    use super::*;

    const SUMMARY: &str = "Number of Clients: 3

MAC Address    AP Name                                        Type ID   State             Protocol Method     Role
-------------------------------------------------------------------------------------------------------------------------
0270.3b11.cd58 AP-FL1-01                                      WLAN 1    Run               11ax(2.4) Dot1x      Local
0270.3b17.4618 AP-FL1-02                                      WLAN 2    IP Learn          11ac     None       Local
0270.3b1d.768e AP-FL2-01                                      WLAN 1    Run               11ax(5)  Dot1x      Local
";

    #[test]
    fn each_wireless_client_is_an_endpoint_of_its_access_point() {
        let rows = iosxe_wireless_clients(SUMMARY);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["mac"], "0270.3b11.cd58");
        assert_eq!(rows[0]["ap_name"], "AP-FL1-01");
        assert_eq!(rows[0]["port"], "WLAN 1");
        assert_eq!(rows[0]["protocol"], "11ax(2.4)");
        assert_eq!(rows[0]["method"], "Dot1x");
        assert_eq!(rows[1]["state"], "IP Learn", "a state of two words");
        let n = crate::tables::normalise("endpoint", &rows[1]);
        assert_eq!(
            n.columns.get("switch").map(String::as_str),
            Some("AP-FL1-02")
        );
        assert_eq!(n.columns.get("port").map(String::as_str), Some("WLAN 2"));
        assert_eq!(
            n.columns.get("seen_via").map(String::as_str),
            Some("wireless")
        );
    }
}

/// IOS and IOS-XE `show spanning-tree detail`: one row per port and
/// instance, with the bridge's own identifier, the port's own identifier,
/// and the designated bridge and port it hears. A port whose designated
/// bridge is another switch's faces that switch's designated port, so this
/// names the far end of a cable even with CDP and LLDP off, and across a
/// switch that runs no spanning tree. PVST+, rapid PVST+ (`is designated
/// forwarding`) and the 802.1D form without a role (`is forwarding`), and
/// MST instances. NX-OS prints the same layout, a vPC port with its kind
/// after its name. Layout from Cisco's command reference and published
/// NX-OS samples; no ntc template reads it. Met on a virtual IOL layer-2
/// switch on IOS-XE 17.18.2 and a Nexus 9300v on NX-OS 10.4(8).
pub fn ios_stp_detail(raw: &str) -> Vec<Value> {
    fn after<'a>(t: &'a str, prefix: &str) -> Option<&'a str> {
        t.find(prefix).map(|i| &t[i + prefix.len()..])
    }
    let mut rows: Vec<Value> = Vec::new();
    let mut bridge: (String, String) = Default::default();
    let mut root: Option<String> = None;
    let mut port: Option<serde_json::Map<String, Value>> = None;
    let flush = |port: &mut Option<serde_json::Map<String, Value>>, rows: &mut Vec<Value>| {
        if let Some(p) = port.take() {
            rows.push(Value::Object(p));
        }
    };
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if t.contains(" is executing ") {
            flush(&mut port, &mut rows);
            bridge = Default::default();
            root = None;
            continue;
        }
        if let Some(rest) = after(t, "Bridge Identifier has priority ") {
            // `32768, sysid 10, address 0200.0c52.0040`: the identifier's
            // priority is the two added.
            let mut prio: u32 = rest
                .split(',')
                .next()
                .and_then(|p| p.trim().parse().ok())
                .unwrap_or(0);
            if let Some(sys) = after(rest, "sysid ")
                .and_then(|s| s.split(',').next())
                .and_then(|s| s.trim().parse::<u32>().ok())
            {
                prio += sys;
            }
            let mac = after(rest, "address ")
                .map(|m| m.trim().to_string())
                .unwrap_or_default();
            bridge = (prio.to_string(), mac);
            continue;
        }
        if let Some(rest) = after(t, "Current root has priority ") {
            root = after(rest, "address ").map(|m| m.trim().to_string());
            continue;
        }
        if t.starts_with("We are the root of the spanning tree") {
            root = Some(bridge.1.clone());
            continue;
        }
        if let Some(rest) = t
            .strip_prefix("Port ")
            .filter(|r| r.starts_with(|c: char| c.is_ascii_digit()))
        {
            // `Port 1 (GigabitEthernet1/0/1) of VLAN0010 is designated forwarding`
            let (Some(open), Some(close)) = (rest.find('('), rest.find(')')) else {
                continue;
            };
            // A line cut short or run into another can close a bracket
            // before it opens one: it names no port.
            if open >= close {
                continue;
            }
            let Some(tail) = after(&rest[close..], " of ") else {
                continue;
            };
            let Some((instance, state)) = tail.split_once(" is ") else {
                continue;
            };
            flush(&mut port, &mut rows);
            let words: Vec<&str> = state
                .split_whitespace()
                .take_while(|w| !w.starts_with('('))
                .collect();
            let (role, state) = match words[..] {
                [role, state, ..] => (role, state),
                [state] => ("", state),
                _ => ("", ""),
            };
            let mut m = serde_json::Map::new();
            m.insert("instance".into(), json!(instance.trim()));
            // NX-OS adds the port's vPC kind: `port-channel31, vPC Peer-link`.
            let name = rest[open + 1..close].split(',').next().unwrap_or("").trim();
            m.insert("interface".into(), json!(name));
            m.insert("role".into(), json!(role));
            m.insert("state".into(), json!(state));
            m.insert("bridge_priority".into(), json!(bridge.0));
            m.insert("bridge_mac".into(), json!(bridge.1));
            if let Some(r) = &root {
                m.insert("root_mac".into(), json!(r));
            }
            port = Some(m);
            continue;
        }
        let Some(p) = port.as_mut() else { continue };
        if let Some(rest) = after(t, "Port path cost ") {
            p.insert(
                "cost".into(),
                json!(rest.split(',').next().unwrap_or("").trim()),
            );
            if let Some(id) = after(rest, "Port Identifier ") {
                p.insert("port_id".into(), json!(id.trim().trim_end_matches('.')));
            }
        } else if let Some(rest) = after(t, "Designated bridge has priority ") {
            p.insert(
                "designated_bridge_priority".into(),
                json!(rest.split(',').next().unwrap_or("").trim()),
            );
            if let Some(m) = after(rest, "address ") {
                p.insert("designated_bridge_mac".into(), json!(m.trim()));
            }
        } else if let Some(rest) = after(t, "Designated port id is ") {
            p.insert(
                "designated_port_id".into(),
                json!(rest.split(',').next().unwrap_or("").trim()),
            );
        }
    }
    flush(&mut port, &mut rows);
    rows
}

#[cfg(test)]
mod stp_detail_tests {
    use super::*;

    /// NX-OS prints the same layout, a vPC port with its kind after the
    /// name (`port-channel31, vPC Peer-link`), the bridge lines unindented
    /// under MST, and a long state wrapped onto the next line. Invented
    /// values in the layout of published NX-OS output (Cisco's genieparser
    /// test samples for this command).
    #[test]
    fn an_nx_os_port_is_named_without_its_vpc_kind() {
        let raw = "LEAF-A# show spanning-tree detail

 VLAN0109 is executing the rstp compatible Spanning Tree protocol
  Bridge Identifier has priority 20480, sysid 109, address 0200.0c90.0001
  Configured hello time 2, max age 20, forward delay 15
  Current root has priority 4205, address 0200.0c90.0009
  Topology change flag not set, detected flag not set

 Port 4126 (port-channel31, vPC Peer-link) of VLAN0109 is root forwarding 
   Port path cost 2, Port priority 128, Port Identifier 128.4126
   Designated root has priority 4205, address 0200.0c90.0009
   Designated bridge has priority 4205, address 0200.0c90.0009
   Designated port id is 128.4126, designated path cost 0
   The port type is network

 Port 4194 (port-channel99, vPC) of VLAN0109 is designated forwarding 
   Port path cost 1, Port priority 128, Port Identifier 128.4194
   Designated bridge has priority 20589, address 0200.0c90.0001
   Designated port id is 128.4194, designated path cost 0

 Port 257 (Ethernet1/2) of VLAN0109 is designated forwarding 
   Port path cost 2, Port priority 128, Port Identifier 128.257
   Designated bridge has priority 20589, address 0200.0c90.0001
   Designated port id is 128.257, designated path cost 0

 MST0000 is executing the mstp compatible Spanning Tree protocol
Bridge Identifier has priority 32768, sysid 0, address 0200.0c90.0001
We are the root of the spanning tree

Port 4125 (port-channel30, vPC Peer-link) of MST0000 is broken  (Bridge Assuran
ce Inconsistent, VPC Peer-link Inconsistent)
Port path cost 500, Port priority 128, Port Identifier 128.4125
Designated bridge has priority 61440, address 0200.0c90.0002
Designated port id is 128.4125, designated path cost 0
";
        let rows = ios_stp_detail(raw);
        let ports: Vec<&str> = rows
            .iter()
            .map(|r| r["interface"].as_str().unwrap())
            .collect();
        assert_eq!(
            ports,
            vec![
                "port-channel31",
                "port-channel99",
                "Ethernet1/2",
                "port-channel30"
            ],
            "{rows:#?}"
        );
        assert_eq!(rows[0]["role"], "root");
        assert_eq!(rows[0]["port_id"], "128.4126");
        assert_eq!(rows[0]["designated_bridge_mac"], "0200.0c90.0009");
        assert_eq!(rows[0]["bridge_priority"], "20589");
        assert_eq!(rows[3]["instance"], "MST0000");
        assert_eq!(rows[3]["state"], "broken");
        assert_eq!(rows[3]["root_mac"], "0200.0c90.0001");
    }

    /// Rapid PVST+ on an access switch: its uplink is its root port and
    /// hears the distribution switch's port 128.10; its access port is
    /// designated. Then the 802.1D form, with no role, on a root bridge.
    #[test]
    fn each_port_says_which_bridge_and_port_it_hears() {
        let raw = " VLAN0010 is executing the rstp compatible Spanning Tree protocol
  Bridge Identifier has priority 32768, sysid 10, address 0200.0c73.0040
  Configured hello time 2, max age 20, forward delay 15, transmit hold-count 6
  Current root has priority 24586, address 0200.0c71.0040
  Root port is 48 (GigabitEthernet1/0/48), cost of root path is 4
  Topology change flag not set, detected flag not set
  Number of topology changes 3 last change occurred 2w1d ago
          from GigabitEthernet1/0/48
  Times:  hold 1, topology change 35, notification 2
          hello 2, max age 20, forward delay 15 
  Timers: hello 0, topology change 0, notification 0, aging 300

 Port 1 (GigabitEthernet1/0/1) of VLAN0010 is designated forwarding 
   Port path cost 4, Port priority 128, Port Identifier 128.1.
   Designated root has priority 24586, address 0200.0c71.0040
   Designated bridge has priority 32778, address 0200.0c73.0040
   Designated port id is 128.1, designated path cost 4
   Timers: message age 0, forward delay 0, hold 0
   Number of transitions to forwarding state: 1
   The port is in the portfast edge mode
   Link type is point-to-point by default
   BPDU: sent 698324, received 0

 Port 48 (GigabitEthernet1/0/48) of VLAN0010 is root forwarding 
   Port path cost 4, Port priority 128, Port Identifier 128.48.
   Designated root has priority 24586, address 0200.0c71.0040
   Designated bridge has priority 24586, address 0200.0c71.0040
   Designated port id is 128.10, designated path cost 0
   Timers: message age 16, forward delay 0, hold 0
   Number of transitions to forwarding state: 1
   Link type is shared by default
   BPDU: sent 4, received 698311

 VLAN0001 is executing the ieee compatible Spanning Tree protocol
  Bridge Identifier has priority 24576, sysid 1, address 0200.0c71.0040
  We are the root of the spanning tree
 Port 10 (GigabitEthernet1/0/10) of VLAN0001 is forwarding
   Port path cost 4, Port priority 128, Port Identifier 128.10.
   Designated root has priority 24577, address 0200.0c71.0040
   Designated bridge has priority 24577, address 0200.0c71.0040
   Designated port id is 128.10, designated path cost 0
";
        let rows = ios_stp_detail(raw);
        assert_eq!(rows.len(), 3, "{rows:#?}");
        assert_eq!(rows[1]["interface"], "GigabitEthernet1/0/48");
        assert_eq!(rows[1]["role"], "root");
        assert_eq!(rows[1]["state"], "forwarding");
        assert_eq!(rows[1]["port_id"], "128.48");
        assert_eq!(rows[1]["bridge_mac"], "0200.0c73.0040");
        assert_eq!(rows[1]["bridge_priority"], "32778");
        assert_eq!(rows[1]["designated_bridge_mac"], "0200.0c71.0040");
        assert_eq!(rows[1]["designated_port_id"], "128.10");
        assert_eq!(rows[1]["root_mac"], "0200.0c71.0040");
        assert_eq!(rows[0]["role"], "designated");
        assert_eq!(
            (
                rows[2]["instance"].as_str(),
                rows[2]["role"].as_str(),
                rows[2]["state"].as_str()
            ),
            (Some("VLAN0001"), Some(""), Some("forwarding"))
        );
        assert_eq!(
            rows[2]["root_mac"], "0200.0c71.0040",
            "the root names itself"
        );
        let n = crate::tables::normalise("stp", &rows[1]);
        assert_eq!(n.columns["instance"], "VLAN0010");
        assert_eq!(n.columns["root_bridge"], "0200.0c71.0040");
        assert_eq!(n.columns["bridge_prio"], "32778");
        assert_eq!(n.columns["role"], "root");
    }
}

/// IOS and IOS-XE `show lacp neighbor`: one row per member port with the
/// partner's system ID (priority and MAC), its port number and key. Two
/// layouts: IOS-XE 17's, a block per port (`Port / System ID / Port Number
/// / Age / Flags`, then priority, oper key and state below), and the older
/// one-line table (`Port Flags Priority Dev ID Age key Key Number State`).
/// From Cisco's Catalyst 9300 17.9 command reference; no ntc template.
/// The one-line layout met on a virtual IOL layer-2 switch on IOS-XE 17.18.2.
pub fn ios_lacp_neighbor(raw: &str) -> Vec<Value> {
    let mut rows: Vec<Value> = Vec::new();
    let mut group: Option<String> = None;
    let is_port = |w: &str| {
        w.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && w.chars().any(|c| c.is_ascii_digit())
            && w.contains('/')
    };
    let mut pending: Option<usize> = None;
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Channel group ") {
            group = rest.split_whitespace().next().map(str::to_string);
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        if w.first().is_some_and(|p| is_port(p)) {
            // 17.x: `Gi2/0/1   32768,0007.eb49.5e80   0xC   19s   SP`
            if w.get(1).is_some_and(|s| s.contains(',')) {
                let (prio, mac) = w[1].split_once(',').unwrap_or(("", w[1]));
                rows.push(json!({"local_interface": w[0], "proto": "lacp", "group": group, "partner_priority": prio, "remote_chassis_id": mac, "remote_port_id": w.get(2), "flags": w.get(4)}));
                pending = Some(rows.len() - 1);
                continue;
            }
            // Older: `Gi0/1  SA  32768  0011.2233.4455  11s  0x0  0x1  0x118  0x3D`
            if w.len() >= 9 {
                rows.push(json!({"local_interface": w[0], "proto": "lacp", "group": group, "flags": w[1], "partner_priority": w[2], "remote_chassis_id": w[3], "partner_key": w[6], "remote_port_id": w[7], "partner_state": w[8]}));
            }
            pending = None;
            continue;
        }
        // 17.x's second line: `32768   0x3   0x3C` under the port's block.
        if let (Some(i), [_, key, state]) = (pending, &w[..]) {
            if key.starts_with("0x") && state.starts_with("0x") {
                if let Some(o) = rows[i].as_object_mut() {
                    o.insert("partner_key".into(), json!(key));
                    o.insert("partner_state".into(), json!(state));
                }
                pending = None;
            }
        }
    }
    rows
}

/// IOS and IOS-XE `show snmp mib ifmib ifindex`: one line per interface,
/// `GigabitEthernet3/0/28: Ifindex = 36`, the SNMP ifIndex an LLDP
/// neighbour may name the port by. The line's layout is the one Cisco's
/// genieparser reads for this command; met on a virtual IOL layer-2 switch
/// on IOS-XE 17.18.2.
pub fn ios_ifmib_ifindex(raw: &str) -> Vec<Value> {
    raw.lines()
        .filter_map(|l| {
            let (name, rest) = l.trim().rsplit_once(": Ifindex =")?;
            let index: u32 = rest.trim().parse().ok()?;
            let name = name.trim();
            // `unrouted VLAN 1003` and the like are no port.
            (!name.is_empty() && !name.contains(' '))
                .then(|| json!({"interface": name, "ifindex": index.to_string()}))
        })
        .collect()
}

/// IOS `show lacp internal`: each member's own LACP port number, which is
/// what its partner's `show lacp neighbor` names it by. Same source.
pub fn ios_lacp_internal(raw: &str) -> Vec<Value> {
    let mut rows = Vec::new();
    let mut group: Option<String> = None;
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Channel group ") {
            group = rest.split_whitespace().next().map(str::to_string);
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        // `Gi2/0/1  SA  bndl  32768  0x3  0x3  0x4  0x3D`
        if w.len() >= 8 && w[0].contains('/') && w[6].starts_with("0x") {
            rows.push(json!({"interface": w[0], "lacp_group": group, "lacp_flags": w[1], "lacp_state": w[2], "lacp_port_priority": w[3], "lacp_admin_key": w[4], "lacp_oper_key": w[5], "lacp_port_number": w[6], "lacp_port_state": w[7]}));
        }
    }
    rows
}

/// IOS `show lacp sys-id`: `32765,0002.4b29.3a00`, the system ID its
/// partners name it by. Same source.
pub fn ios_lacp_sys_id(raw: &str) -> Vec<Value> {
    raw.lines()
        .map(str::trim)
        .find_map(|t| {
            t.split_once(',')
                .filter(|(p, m)| p.chars().all(|c| c.is_ascii_digit()) && m.contains('.'))
        })
        .map(|(p, m)| vec![json!({"lacp_priority": p, "lacp_system_id": m.trim()})])
        .unwrap_or_default()
}

/// The readers on replies captured from virtual devices in a lab and
/// anonymised: an IOL layer-2 switch on IOS-XE 17.18.2 and a Nexus 9300v
/// on NX-OS 10.4(8) (`corelens-discover/fixtures/iol1718_l2_a` and
/// `nx9300v104_a`). The IOL switch's Port-channel1 has a member to each
/// Nexus of a vPC pair, its Port-channel2 two members to a second IOL
/// switch.
#[cfg(test)]
mod lab_tests {
    use super::*;

    fn lab(dir: &str, name: &str) -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../corelens-discover/fixtures")
                .join(dir)
                .join(name),
        )
        .unwrap()
    }

    #[test]
    fn an_iol_17_18_switch_s_spanning_tree_ports() {
        let rows = ios_stp_detail(&lab("iol1718_l2_a", "show_spanning_tree_detail.txt"));
        assert_eq!(rows.len(), 11, "{rows:#?}");
        let po1 = &rows[2];
        assert_eq!(
            (
                po1["instance"].as_str(),
                po1["interface"].as_str(),
                po1["role"].as_str(),
                po1["state"].as_str()
            ),
            (
                Some("VLAN0001"),
                Some("Port-channel1"),
                Some("root"),
                Some("forwarding")
            )
        );
        assert_eq!(po1["port_id"], "128.65");
        assert_eq!(po1["bridge_priority"], "32769");
        assert_eq!(po1["bridge_mac"], "aabb.cc00.5000");
        assert_eq!(po1["root_mac"], "02aa.0300.1b08");
        // The vPC pair answers as one bridge, by its vPC system MAC.
        assert_eq!(po1["designated_bridge_mac"], "0023.04ee.be0a");
        assert_eq!(po1["designated_port_id"], "144.9");
        // VLAN 99 has no switch above it: this one is its root.
        let v99: Vec<&Value> = rows
            .iter()
            .filter(|r| r["instance"] == "VLAN0099")
            .collect();
        assert_eq!(v99.len(), 2);
        assert!(v99.iter().all(|r| r["root_mac"] == "aabb.cc00.5000"));
    }

    #[test]
    fn a_nexus_9300v_10_4_s_spanning_tree_ports_without_their_vpc_kind() {
        let rows = ios_stp_detail(&lab("nx9300v104_a", "show_spanning_tree_detail.txt"));
        assert_eq!(rows.len(), 10, "{rows:#?}");
        let names: Vec<&str> = rows[..3]
            .iter()
            .map(|r| r["interface"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["port-channel10", "port-channel100", "Ethernet1/4"]);
        assert_eq!(rows[1]["role"], "designated");
        assert_eq!(rows[1]["port_id"], "128.4195");
        // This switch is the root: it names itself.
        assert!(rows.iter().all(|r| r["root_mac"] == "02aa.0300.1b08"));
    }

    #[test]
    fn an_iol_17_18_switch_s_ifindexes() {
        let rows = ios_ifmib_ifindex(&lab("iol1718_l2_a", "show_snmp_mib_ifmib_ifindex.txt"));
        assert_eq!(rows.len(), 12, "{rows:#?}");
        assert!(rows.contains(&json!({"interface": "Port-channel1", "ifindex": "10"})));
        assert!(
            rows.contains(&json!({"interface": "Ethernet1/2", "ifindex": "7"})),
            "the last line, with no line end"
        );
    }

    #[test]
    fn an_iol_17_18_switch_s_lacp_partners_in_the_one_line_layout() {
        let rows = ios_lacp_neighbor(&lab("iol1718_l2_a", "show_lacp_neighbor.txt"));
        assert_eq!(rows.len(), 4, "{rows:#?}");
        assert_eq!(rows[0]["local_interface"], "Et0/1");
        assert_eq!(rows[0]["group"], "1");
        assert_eq!(rows[0]["remote_chassis_id"], "0023.04ee.be0a");
        assert_eq!(rows[0]["remote_port_id"], "0x103");
        assert_eq!(rows[3]["local_interface"], "Et1/0");
        assert_eq!(rows[3]["group"], "2");
        assert_eq!(rows[3]["remote_port_id"], "0x101");
        // The second switch's own port numbers are what this one hears.
        let theirs = ios_lacp_internal(&lab("iol1718_l2_b", "show_lacp_internal.txt"));
        let numbers: Vec<&str> = theirs
            .iter()
            .filter(|r| r["lacp_group"] == "2")
            .map(|r| r["lacp_port_number"].as_str().unwrap())
            .collect();
        assert_eq!(numbers, ["0x4", "0x101"]);
        let sys = ios_lacp_sys_id(&lab("iol1718_l2_b", "show_lacp_sys_id.txt"));
        assert_eq!(sys[0]["lacp_system_id"], rows[3]["remote_chassis_id"]);
    }

    #[test]
    fn an_iol_17_18_switch_s_trunks() {
        let rows = ios_interfaces_trunk(&lab("iol1718_l2_a", "show_interfaces_trunk.txt"));
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(rows[0]["interface"], "Po1");
    }
}

#[cfg(test)]
mod lacp_tests {
    use super::*;

    #[test]
    fn each_interface_has_its_ifindex() {
        let raw = "GigabitEthernet3/0/28: Ifindex = 36\nunrouted VLAN 1003: Ifindex = 7\nVlan10: Ifindex = 52\nTe1/1/1: Ifindex = 61\n";
        let rows = ios_ifmib_ifindex(raw);
        assert_eq!(
            rows,
            vec![
                json!({"interface": "GigabitEthernet3/0/28", "ifindex": "36"}),
                json!({"interface": "Vlan10", "ifindex": "52"}),
                json!({"interface": "Te1/1/1", "ifindex": "61"}),
            ]
        );
        assert!(ios_ifmib_ifindex("% Invalid input detected at '^' marker.").is_empty());
    }

    /// The examples in Cisco's Catalyst 9300 17.9 command reference.
    #[test]
    fn a_member_names_its_partner_s_system_and_port() {
        let raw = "Flags: S - Device is sending Slow LACPDUs  F - Device is sending Fast LACPDUs
       A - Device is in Active mode        P - Device is in Passive mode

Channel group 3 neighbors

Partner\u{2019}s information:

          Partner                Partner               Partner
Port      System ID              Port Number   Age     Flags
Gi2/0/1   32768,0007.eb49.5e80   0xC             19s    SP

          LACP Partner           Partner       Partner
          Port Priority          Oper Key      Port State
          32768                  0x3           0x3C

Partner\u{2019}s information:

          Partner                Partner               Partner
Port      System ID              Port Number   Age     Flags
Gi2/0/2   32768,0007.eb49.5e80   0xD             15s    SP

          LACP Partner           Partner       Partner
          Port Priority          Oper Key      Port State
          32768                  0x3           0x3C
";
        let rows = ios_lacp_neighbor(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(rows[1]["local_interface"], "Gi2/0/2");
        assert_eq!(rows[1]["remote_chassis_id"], "0007.eb49.5e80");
        assert_eq!(rows[1]["remote_port_id"], "0xD");
        assert_eq!(rows[1]["partner_key"], "0x3");
        assert_eq!(rows[0]["group"], "3");
        let n = crate::tables::normalise("neighbor", &rows[0]);
        assert_eq!(
            (
                n.columns["local_if"].as_str(),
                n.columns["proto"].as_str(),
                n.columns["rem_chassis_id"].as_str(),
                n.columns["rem_port_id"].as_str()
            ),
            ("Gi2/0/1", "lacp", "0007.eb49.5e80", "0xC")
        );
        // The older one-line table.
        let old = "Channel group 1 neighbors\n\nPartner's information:\n\n                  LACP port                        Admin  Oper   Port    Port\nPort      Flags   Priority  Dev ID          Age    key    Key    Number  State\nGi0/1     SA      32768     0011.2233.4455  11s    0x0    0x1    0x118   0x3D\n";
        let rows = ios_lacp_neighbor(old);
        assert_eq!(
            (
                rows[0]["remote_chassis_id"].as_str(),
                rows[0]["remote_port_id"].as_str()
            ),
            (Some("0011.2233.4455"), Some("0x118"))
        );
    }

    #[test]
    fn a_member_s_own_port_number_and_the_system_id() {
        let raw = "Flags:  S - Device is requesting Slow LACPDUs
        F - Device is requesting Fast LACPDUs
        A - Device is in Active mode       P - Device is in Passive mode

Channel group 1
                           LACP port    Admin    Oper    Port     Port
Port      Flags   State    Priority     Key      Key     Number   State
Gi2/0/1    SA      bndl     32768         0x3     0x3       0x4    0x3D
Gi2/0/2    SA      bndl     32768         0x3     0x3       0x5    0x3D
";
        let rows = ios_lacp_internal(raw);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (
                rows[1]["interface"].as_str(),
                rows[1]["lacp_port_number"].as_str()
            ),
            (Some("Gi2/0/2"), Some("0x5"))
        );
        let n = crate::tables::normalise("interface", &rows[0]);
        assert_eq!(n.columns["name"], "Gi2/0/1");
        assert!(
            !n.columns.contains_key("oper"),
            "bndl is LACP's state, not the port's: {n:?}"
        );
        assert_eq!(
            ios_lacp_sys_id("32765,0002.4b29.3a00\n")[0]["lacp_system_id"],
            "0002.4b29.3a00"
        );
    }
}

/// IOS and IOS-XE `show aaa servers`: one row per RADIUS or TACACS+
/// server, its address, ports, name and whether the switch holds it up or
/// dead, with its dead count and request counters. Layout from the IOS-XE
/// command reference, as the simulated networks print it; no ntc template.
pub fn ios_aaa_servers(raw: &str) -> Vec<Value> {
    fn field<'a>(t: &'a str, key: &str) -> Option<&'a str> {
        let i = t.find(key)?;
        t[i + key.len()..].split([',', ' ']).find(|s| !s.is_empty())
    }
    let mut rows: Vec<serde_json::Map<String, Value>> = Vec::new();
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        // `RADIUS: id 1, priority 1, host 10.100.0.11, auth-port 1812, acct-port 1813, hostname RADIUS-1`
        if let Some((proto, rest)) = t
            .split_once(": id ")
            .filter(|(p, _)| matches!(*p, "RADIUS" | "TACACS+"))
        {
            let mut m = serde_json::Map::new();
            m.insert(
                "proto".into(),
                json!(if proto == "RADIUS" {
                    "radius"
                } else {
                    "tacacs+"
                }),
            );
            for (k, col) in [
                ("host ", "address"),
                ("auth-port ", "auth_port"),
                ("acct-port ", "acct_port"),
                ("hostname ", "name"),
                ("priority ", "priority"),
            ] {
                if let Some(v) = field(rest, k) {
                    m.insert(col.into(), json!(v));
                }
            }
            rows.push(m);
            continue;
        }
        let Some(m) = rows.last_mut() else { continue };
        if let Some(rest) = t.strip_prefix("State: current ") {
            m.insert(
                "state".into(),
                json!(rest
                    .split(',')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()),
            );
        } else if let Some(rest) = t.strip_prefix("Dead: ") {
            if let Some(n) = field(rest, "count ") {
                m.insert("dead_count".into(), json!(n));
            }
        } else if let Some(rest) = t.strip_prefix("Authen: ") {
            for (k, col) in [
                ("request ", "auth_requests"),
                ("timeouts ", "auth_timeouts"),
            ] {
                if let Some(v) = field(rest, k) {
                    m.insert(col.into(), json!(v));
                }
            }
        }
    }
    rows.into_iter().map(Value::Object).collect()
}

/// IOS and IOS-XE `show ipv6 access-list`: each IPv6 access list's rules,
/// a row per rule with its sequence number, action, protocol, the two ends
/// with their ports, and its hit count. A rule is printed as
/// `permit tcp any host 2001:DB8::1 eq 22 (14 matches) sequence 20`: the
/// sequence number last, the hit count in brackets before it, and the
/// address as `any`, `host <address>` or `<prefix>/<length>`. Reconstructed
/// from the IPv6 command reference's examples, not from a captured device:
/// the ntc template for this command reads neither a named port nor the
/// hit count, so a rule with either was lost.
pub fn ios_ipv6_access_lists(raw: &str) -> Vec<Value> {
    const PORT_OPS: &[&str] = &["eq", "neq", "lt", "gt"];
    let mut rows = Vec::new();
    let mut acl: Option<String> = None;
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("IPv6 access list ") {
            acl = rest.split_whitespace().next().map(str::to_string);
            continue;
        }
        let Some(name) = &acl else { continue };
        let w: Vec<&str> = t.split_whitespace().collect();
        let Some(&action) = w.first() else { continue };
        if action != "permit" && action != "deny" {
            continue;
        }
        let Some(seq_at) = w.iter().rposition(|x| *x == "sequence") else {
            continue;
        };
        let Some(seq) = w
            .get(seq_at + 1)
            .filter(|s| s.chars().all(|c| c.is_ascii_digit()))
        else {
            continue;
        };
        let body = &w[..seq_at];
        let mut row = serde_json::Map::new();
        row.insert("acl_name".into(), json!(name));
        row.insert("acl_type".into(), json!("ipv6"));
        row.insert("seq".into(), json!(seq));
        row.insert("action".into(), json!(action));
        // `(14 matches)` before the sequence number.
        if let Some(i) = body.iter().position(|x| *x == "matches)") {
            if let Some(n) = i.checked_sub(1).and_then(|j| body[j].strip_prefix('(')) {
                row.insert("matches".into(), json!(n));
            }
        }
        let Some(&proto) = body.get(1) else { continue };
        row.insert("protocol".into(), json!(proto));
        let mut i = 2;
        // One end: `any`, `host <a>`, `<prefix>/<len>`, `object-group <n>`,
        // and its port when one follows.
        let end = |i: &mut usize| -> Option<(String, Option<String>)> {
            let addr = match *body.get(*i)? {
                "any" => {
                    *i += 1;
                    "any".to_string()
                }
                "host" => {
                    let a = body.get(*i + 1)?;
                    *i += 2;
                    format!("{}/128", a.to_ascii_lowercase())
                }
                "object-group" | "addrgroup" => {
                    let g = body.get(*i + 1)?;
                    *i += 2;
                    format!("object-group {g}")
                }
                p if p.contains('/') && p.contains(':') => {
                    *i += 1;
                    p.to_ascii_lowercase()
                }
                _ => return None,
            };
            let port = match body.get(*i).copied() {
                Some(op) if PORT_OPS.contains(&op) => {
                    let p = body.get(*i + 1)?;
                    *i += 2;
                    Some(format!("{op} {p}"))
                }
                Some("range") => {
                    let (a, b) = (body.get(*i + 1)?, body.get(*i + 2)?);
                    *i += 3;
                    Some(format!("range {a} {b}"))
                }
                _ => None,
            };
            Some((addr, port))
        };
        let Some((src, src_port)) = end(&mut i) else {
            continue;
        };
        let Some((dst, dst_port)) = end(&mut i) else {
            continue;
        };
        row.insert("src".into(), json!(src));
        row.insert("dst".into(), json!(dst));
        if let Some(p) = src_port {
            row.insert("src_port_spec".into(), json!(p));
        }
        if let Some(p) = dst_port {
            row.insert("dst_port_spec".into(), json!(p));
        }
        rows.push(Value::Object(row));
    }
    rows
}

#[cfg(test)]
mod ipv6_acl_tests {
    use super::*;

    /// Reconstructed from the IPv6 command reference's examples, not from
    /// a captured device: a named port, a hit count, a host, a prefix, a
    /// port range and a reflexive list's extras.
    #[test]
    fn each_ipv6_rule_is_a_row_with_its_ends_and_hits() {
        let raw = "IPv6 access list inbound
    permit tcp any any eq bgp reflect tcptraffic (8 matches) sequence 10
    permit tcp host 2001:DB8:1::32 eq telnet 2001:DB8:2::/48 range 11000 11010 (15 matches) sequence 20
    deny ipv6 any any log sequence 30
IPv6 access list tcptraffic (reflexive) (per-user)
    permit tcp host 2001:DB8:1::32 eq bgp host 2001:DB8:2::32 eq 11000 timeout 300 (time left 243) sequence 1
";
        let rows = ios_ipv6_access_lists(raw);
        assert_eq!(rows.len(), 4, "{rows:#?}");
        let n: Vec<crate::tables::Normalised> = rows
            .iter()
            .map(|r| crate::tables::normalise("acl", r))
            .collect();
        let c = |i: usize, k: &str| n[i].columns.get(k).cloned().unwrap_or_default();
        assert_eq!(
            (
                c(0, "name"),
                c(0, "type"),
                c(0, "seq"),
                c(0, "src"),
                c(0, "dst"),
                c(0, "dst_port"),
                c(0, "hits")
            ),
            (
                "inbound".into(),
                "ipv6".into(),
                "10".into(),
                "any".into(),
                "any".into(),
                "eq bgp".into(),
                "8".into()
            )
        );
        assert_eq!(
            (
                c(1, "src"),
                c(1, "src_port"),
                c(1, "dst"),
                c(1, "dst_port"),
                c(1, "hits")
            ),
            (
                "2001:db8:1::32/128".into(),
                "eq telnet".into(),
                "2001:db8:2::/48".into(),
                "range 11000 11010".into(),
                "15".into()
            )
        );
        assert_eq!(
            (c(2, "action"), c(2, "proto"), c(2, "hits")),
            ("deny".into(), "ipv6".into(), String::new())
        );
        assert_eq!(
            (c(3, "name"), c(3, "seq"), c(3, "dst"), c(3, "dst_port")),
            (
                "tcptraffic".into(),
                "1".into(),
                "2001:db8:2::32/128".into(),
                "eq 11000".into()
            )
        );
    }
}

/// IOS `show glbp brief`: a row per GLBP group, its interface, group,
/// virtual address, priority, this router's state for the group (the
/// active gateway, the standby or listening) and the other gateway it
/// names, with the group's forwarders and their virtual MACs beside it.
/// A forwarder's line (`Fwd` a number, `Address` a MAC) is part of its
/// group, never a group of its own. Reconstructed from the IOS first-hop
/// redundancy command reference's example, not from a captured device; no
/// ntc template reads it.
pub fn ios_glbp_brief(raw: &str) -> Vec<Value> {
    let mut groups: Vec<serde_json::Map<String, Value>> = Vec::new();
    let other = |r: &str| {
        (r != "local" && r != "-" && r.parse::<std::net::IpAddr>().is_ok()).then(|| r.to_string())
    };
    for line in raw.replace("\r\n", "\n").lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        // `Gi1/0/1  10  -  110 Active  10.21.8.10  local  10.21.8.31`
        let [iface, grp, fwd, pri, state, address, active, standby] = w[..] else {
            continue;
        };
        if !grp.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if fwd == "-" {
            let mut m = serde_json::Map::new();
            m.insert("proto".into(), json!("glbp"));
            m.insert("interface".into(), json!(iface));
            m.insert("group".into(), json!(grp));
            m.insert("virtual_ip".into(), json!(address));
            if pri != "-" {
                m.insert("priority".into(), json!(pri));
            }
            m.insert("state".into(), json!(state.to_ascii_lowercase()));
            m.insert("active_gateway".into(), json!(active));
            m.insert("standby_gateway".into(), json!(standby));
            // The gateway on the far side of the group: the active one when
            // this router is not, otherwise the standby.
            if let Some(peer) = other(active).or_else(|| other(standby)) {
                m.insert("peer".into(), json!(peer));
            }
            groups.push(m);
        } else if fwd.chars().all(|c| c.is_ascii_digit()) {
            let Some(g) = groups
                .iter_mut()
                .rev()
                .find(|g| g["interface"] == iface && g["group"] == grp)
            else {
                continue;
            };
            let f = format!("{fwd} {} {address} {active}", state.to_ascii_lowercase());
            match g.get_mut("forwarders") {
                Some(Value::String(s)) => {
                    s.push_str(", ");
                    s.push_str(&f);
                }
                _ => {
                    g.insert("forwarders".into(), json!(f));
                }
            }
        }
    }
    groups.into_iter().map(Value::Object).collect()
}

/// Catalyst 9000 `show stackwise-virtual`: a row per member switch of the
/// StackWise Virtual pair, its switch number and the ports of its virtual
/// link, with the domain number. A pair with StackWise Virtual disabled
/// gives no rows. Reconstructed from the StackWise Virtual configuration
/// guide's example, not from a captured device; no ntc template reads it.
pub fn ios_stackwise_virtual(raw: &str) -> Vec<Value> {
    let mut domain = None;
    let mut enabled = false;
    let mut rows: Vec<serde_json::Map<String, Value>> = Vec::new();
    let mut table = false;
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if let Some((k, v)) = t.split_once(':') {
            match k.trim() {
                "Stackwise Virtual" => enabled = v.trim().eq_ignore_ascii_case("enabled"),
                "Domain Number" => domain = Some(v.trim().to_string()),
                _ => {}
            }
            continue;
        }
        if t.starts_with("Switch") && t.contains("Ports") {
            table = true;
            continue;
        }
        if !table || t.is_empty() || t.starts_with('-') {
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        match w[..] {
            [switch, link, port]
                if switch.chars().all(|c| c.is_ascii_digit())
                    && link.chars().all(|c| c.is_ascii_digit()) =>
            {
                let mut m = serde_json::Map::new();
                m.insert("kind".into(), json!("stackwise-virtual"));
                m.insert("switch".into(), json!(switch));
                m.insert("svl".into(), json!(link));
                m.insert("peer_link".into(), json!(port));
                rows.push(m);
            }
            // A further port of the same switch's link, alone on its line.
            [port] => {
                if let Some(Value::String(s)) = rows.last_mut().and_then(|m| m.get_mut("peer_link"))
                {
                    s.push_str(", ");
                    s.push_str(port);
                }
            }
            _ => {}
        }
    }
    if !enabled {
        return Vec::new();
    }
    for m in &mut rows {
        if let Some(d) = &domain {
            m.insert("domain".into(), json!(d));
        }
    }
    rows.into_iter().map(Value::Object).collect()
}

#[cfg(test)]
mod glbp_tests {
    use super::*;

    /// Reconstructed from the IOS first-hop redundancy command reference,
    /// not from a captured device: this router the active gateway of one
    /// group and listening in another, each with its forwarders.
    #[test]
    fn each_glbp_group_is_one_row_with_its_peer_and_forwarders() {
        let raw = "Interface   Grp  Fwd Pri State    Address         Active router   Standby router
Vl10        10   -   110 Active   10.10.0.1       local           10.10.0.3
Vl10        10   1   -   Active   0007.b400.0a01  local           -
Vl10        10   2   -   Listen   0007.b400.0a02  10.10.0.3       -
Vl20        20   -   100 Standby  10.20.0.1       10.20.0.3       local
Vl20        20   1   -   Listen   0007.b400.1401  10.20.0.3       -
Vl20        20   2   -   Active   0007.b400.1402  local           -
";
        let rows = ios_glbp_brief(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        let n: Vec<_> = rows
            .iter()
            .map(|r| crate::tables::normalise("fhrp", r))
            .collect();
        let c = |i: usize, k: &str| n[i].columns.get(k).cloned().unwrap_or_default();
        assert_eq!(
            (
                c(0, "proto"),
                c(0, "interface"),
                c(0, "group"),
                c(0, "vip"),
                c(0, "prio"),
                c(0, "state"),
                c(0, "peer_ip")
            ),
            (
                "glbp".into(),
                "Vl10".into(),
                "10".into(),
                "10.10.0.1".into(),
                "110".into(),
                "active".into(),
                "10.10.0.3".into()
            )
        );
        assert_eq!(
            (c(1, "state"), c(1, "peer_ip")),
            ("standby".into(), "10.20.0.3".into())
        );
        assert_eq!(
            rows[0]["forwarders"],
            "1 active 0007.b400.0a01 local, 2 listen 0007.b400.0a02 10.10.0.3"
        );
        assert!(ios_glbp_brief("").is_empty());
    }
}

#[cfg(test)]
mod svl_tests {
    use super::*;

    /// Reconstructed from the StackWise Virtual configuration guide, not
    /// from a captured device.
    #[test]
    fn each_stackwise_virtual_member_names_its_link_ports() {
        let raw = "Stackwise Virtual Configuration:
--------------------------------
Stackwise Virtual : Enabled
Domain Number : 10

Switch  Stackwise Virtual Link  Ports
------  ----------------------  ------
1       1                       TenGigabitEthernet1/0/47
                                TenGigabitEthernet1/0/48
2       1                       TenGigabitEthernet2/0/47
                                TenGigabitEthernet2/0/48
";
        let rows = ios_stackwise_virtual(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        let n = crate::tables::normalise("ha_pair", &rows[1]);
        assert_eq!(
            (
                n.columns["kind"].as_str(),
                n.columns["member"].as_str(),
                n.columns["peer_link"].as_str()
            ),
            (
                "stackwise-virtual",
                "2",
                "TenGigabitEthernet2/0/47, TenGigabitEthernet2/0/48"
            )
        );
        assert_eq!(rows[0]["domain"], "10");
        assert!(ios_stackwise_virtual("Stackwise Virtual Configuration:\n--------------------------------\nStackwise Virtual : Disabled\n").is_empty());
    }
}

#[cfg(test)]
mod aaa_tests {
    use super::*;

    #[test]
    fn each_server_is_named_with_its_state() {
        let raw = "RADIUS: id 1, priority 1, host 10.100.0.11, auth-port 1812, acct-port 1813, hostname RADIUS-1
     State: current DEAD, duration 6202s, previous duration 5624714s
     Dead: total time 6202s, count 18
     Quarantined: No
     Authen: request 3702, timeouts 412, failover 0, retransmission 0
             Response: accept 3290, reject 0, challenge 0
RADIUS: id 2, priority 2, host 10.100.0.12, auth-port 1812, acct-port 1813, hostname RADIUS-2
     State: current UP, duration 5630820s, previous duration 0s
     Dead: total time 0s, count 0
TACACS+: id 3, priority 1, host 192.0.2.40, auth-port 49, acct-port 49, hostname TAC-1
     State: current UP, duration 120s, previous duration 0s
";
        let rows = ios_aaa_servers(raw);
        assert_eq!(rows.len(), 3, "{rows:#?}");
        assert_eq!(
            (
                rows[0]["proto"].as_str(),
                rows[0]["address"].as_str(),
                rows[0]["state"].as_str(),
                rows[0]["dead_count"].as_str(),
                rows[0]["auth_timeouts"].as_str()
            ),
            (
                Some("radius"),
                Some("10.100.0.11"),
                Some("dead"),
                Some("18"),
                Some("412")
            )
        );
        assert_eq!(
            (rows[1]["name"].as_str(), rows[1]["state"].as_str()),
            (Some("RADIUS-2"), Some("up"))
        );
        assert_eq!(
            (rows[2]["proto"].as_str(), rows[2]["auth_port"].as_str()),
            (Some("tacacs+"), Some("49"))
        );
        let n = crate::tables::normalise("aaa_server", &rows[0]);
        assert_eq!(
            (
                n.columns["proto"].as_str(),
                n.columns["address"].as_str(),
                n.columns["state"].as_str()
            ),
            ("radius", "10.100.0.11", "dead")
        );
        assert!(
            !n.columns.contains_key("auth_requests"),
            "counters are not facts that change run to run"
        );
    }
}

/// IOS-XE `show device-tracking database`: each binding a switch learned
/// (DHCP, ARP, ND), its address, MAC, port, VLAN and state. The ARP table
/// and the endpoints both read it. Layout from the IOS-XE SISF guide, as the
/// simulated switches print it; no ntc template.
pub fn ios_device_tracking(raw: &str) -> Vec<Value> {
    const SOURCES: &[&str] = &["L", "S", "ND", "ARP", "DH4", "DH6", "PKT", "API"];
    let mut rows = Vec::new();
    for line in raw.replace("\r\n", "\n").lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        // `DH4 10.10.0.101  0210.0101.0001  Gi1/0/1  10  0024  181s  REACHABLE  141 s(79665 s)`
        let [source, ip, mac, port, vlan, _prlvl, age, state, ..] = w[..] else {
            continue;
        };
        if !SOURCES.contains(&source)
            || ip.parse::<std::net::IpAddr>().is_err()
            || !vlan.chars().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        rows.push(json!({"ip": ip, "mac": mac, "interface": port, "vlan": vlan, "age": age, "state": state.to_ascii_lowercase(), "learned_by": source, "seen_via": "device-tracking"}));
    }
    rows
}

/// IOS `show device-sensor cache all`: what each device on a port said
/// about itself, as the switch's device sensor heard it: the DHCP host name
/// and vendor class (options 12 and 60), CDP's and LLDP's names, platform,
/// description and capabilities, and an HTTP user agent. Each value is
/// printed as hex bytes, header first, and a long one wraps onto lines of
/// bytes alone. Layout from the IOS device sensor configuration guide; no
/// ntc template, and not yet met on hardware.
pub fn ios_device_sensor(raw: &str) -> Vec<Value> {
    struct Entry {
        mac: String,
        port: String,
        fields: Vec<(String, u32, Vec<u8>)>,
    }
    let is_byte = |t: &str| t.len() == 2 && t.chars().all(|c| c.is_ascii_hexdigit());
    let mut entries: Vec<Entry> = Vec::new();
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Device:") {
            // `Device: 0000.5e00.5301 on port GigabitEthernet1/0/5`
            let w: Vec<&str> = rest.split_whitespace().collect();
            if let [mac, "on", "port", port, ..] = w[..] {
                entries.push(Entry {
                    mac: mac.to_string(),
                    port: port.to_string(),
                    fields: Vec::new(),
                });
            }
            continue;
        }
        let Some(entry) = entries.last_mut() else {
            continue;
        };
        let w: Vec<&str> = t.split_whitespace().collect();
        // `DHCP   12:host-name   17 0C 0F 44 45 ...`
        if let [proto, type_name, _len, bytes @ ..] = &w[..] {
            if let Some((num, _)) = type_name.split_once(':') {
                if let (Ok(num), true) = (
                    num.parse::<u32>(),
                    ["DHCP", "CDP", "LLDP", "HTTP", "MDNS", "H323", "SIP"].contains(proto),
                ) {
                    let data: Vec<u8> = bytes
                        .iter()
                        .filter(|b| is_byte(b))
                        .filter_map(|b| u8::from_str_radix(b, 16).ok())
                        .collect();
                    entry.fields.push((proto.to_string(), num, data));
                    continue;
                }
            }
        }
        // A wrapped value: a line of bytes and nothing else.
        if !w.is_empty() && w.iter().all(|b| is_byte(b)) {
            if let Some(last) = entry.fields.last_mut() {
                last.2
                    .extend(w.iter().filter_map(|b| u8::from_str_radix(b, 16).ok()));
            }
        }
    }
    // The value without the option's or TLV's own header.
    fn body(proto: &str, num: u32, data: &[u8]) -> Vec<u8> {
        let skip = match proto {
            "DHCP" if data.first() == Some(&(num as u8)) => 2,
            "CDP" if data.len() >= 4 && u16::from_be_bytes([data[0], data[1]]) as u32 == num => 4,
            "LLDP" if data.first().map(|b| (*b >> 1) as u32) == Some(num) => 2,
            _ => 0,
        };
        data.get(skip..).unwrap_or_default().to_vec()
    }
    fn text(b: &[u8]) -> String {
        String::from_utf8_lossy(b)
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .to_string()
    }
    fn bits(mask: u32, names: &[(u32, &str)]) -> String {
        names
            .iter()
            .filter(|(bit, _)| mask & bit != 0)
            .map(|(_, n)| *n)
            .collect::<Vec<_>>()
            .join(", ")
    }
    const CDP_CAPS: &[(u32, &str)] = &[
        (0x01, "Router"),
        (0x02, "Trans-Bridge"),
        (0x04, "Source-Route-Bridge"),
        (0x08, "Switch"),
        (0x10, "Host"),
        (0x20, "IGMP"),
        (0x40, "Repeater"),
        (0x80, "Phone"),
    ];
    const LLDP_CAPS: &[(u32, &str)] = &[
        (0x01, "Other"),
        (0x02, "Repeater"),
        (0x04, "Bridge"),
        (0x08, "WLAN Access Point"),
        (0x10, "Router"),
        (0x20, "Telephone"),
        (0x40, "DOCSIS"),
        (0x80, "Station Only"),
    ];
    let mut rows = Vec::new();
    for e in entries {
        let mut row = serde_json::Map::new();
        row.insert("mac".into(), json!(e.mac));
        row.insert("interface".into(), json!(e.port));
        let mut put = |k: &str, v: String| {
            if !v.is_empty() && !row.contains_key(k) {
                row.insert(k.into(), json!(v));
            }
        };
        for (proto, num, data) in &e.fields {
            let b = body(proto, *num, data);
            match (proto.as_str(), *num) {
                ("DHCP", 12) => put("host_name", text(&b)),
                ("DHCP", 60) => put("vendor_class", text(&b)),
                ("CDP", 1) | ("LLDP", 5) => put("system_name", text(&b)),
                ("CDP", 6) => put("platform", text(&b)),
                ("CDP", 5) | ("LLDP", 6) => put("system_description", text(&b)),
                ("CDP", 4) if b.len() >= 4 => put(
                    "capabilities",
                    bits(u32::from_be_bytes([b[0], b[1], b[2], b[3]]), CDP_CAPS),
                ),
                ("LLDP", 7) if b.len() >= 4 => put(
                    "capabilities",
                    bits(u16::from_be_bytes([b[2], b[3]]) as u32, LLDP_CAPS),
                ),
                ("HTTP", _) => put("user_agent", text(&b)),
                _ => {}
            }
        }
        if row.len() > 2 {
            rows.push(Value::Object(row));
        }
    }
    rows
}

/// A Catalyst 9800's `show ap lldp neighbors`: each AP and the switch port
/// it is plugged into, as the AP's own LLDP saw it. Fields carry no spaces.
/// Layout as the simulated controller prints it, from the 9800 command
/// reference; no ntc template.
pub fn iosxe_ap_lldp_neighbors(raw: &str) -> Vec<Value> {
    let mut rows = Vec::new();
    let mut table = false;
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if t.starts_with("AP Name") {
            table = true;
            continue;
        }
        if !table || t.is_empty() || t.starts_with('-') {
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        let [ap, ap_ip, switch, switch_ip, port] = w[..] else {
            continue;
        };
        rows.push(json!({"ap_name": ap, "ap_ip": ap_ip, "nbr_switch": switch, "nbr_ip": switch_ip, "nbr_port": port}));
    }
    rows
}

#[cfg(test)]
mod tracking_tests {
    use super::*;

    /// Reconstructed from the device sensor configuration guide's layout,
    /// not captured from a switch: names, MACs and values are made up.
    #[test]
    fn the_device_sensor_cache_gives_each_device_s_own_words() {
        let hex = |s: &str| {
            s.bytes()
                .map(|b| format!("{b:02X}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let host = format!("0C 0F {}", hex("DESKTOP-TEST001"));
        let class = format!("3C 08 {}", hex("MSFT 5.0"));
        let platform = format!("00 06 00 17 {}", hex("Cisco IP Phone 8845"));
        let raw = format!(
            "Device: 0000.5e00.5301 on port GigabitEthernet1/0/5\n--------------------------------------------------\nProto Type:Name                          Len Value\nDHCP   12:host-name                      17 {}\n          {}\nDHCP   60:class-identifier               10 {class}\nDHCP   55:parameter-request-list          5 37 03 01 03 06\n\nDevice: 0000.5e00.5302 on port GigabitEthernet1/0/6\n--------------------------------------------------\nProto Type:Name                          Len Value\nCDP     6:platform-type                  23 {platform}\nCDP     4:capabilities-type               8 00 04 00 08 00 00 04 90\nDevice: 0000.5e00.5303 on port GigabitEthernet1/0/7\nProto Type:Name                          Len Value\nDHCP   55:parameter-request-list          5 37 03 01 03 06\n",
            &host[..30],
            host[30..].trim()
        );
        let rows = ios_device_sensor(&raw);
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[0]["mac"], "0000.5e00.5301");
        assert_eq!(rows[0]["interface"], "GigabitEthernet1/0/5");
        assert_eq!(rows[0]["host_name"], "DESKTOP-TEST001");
        assert_eq!(rows[0]["vendor_class"], "MSFT 5.0");
        assert_eq!(rows[1]["platform"], "Cisco IP Phone 8845");
        assert_eq!(rows[1]["capabilities"], "Host, Phone");
    }

    #[test]
    fn each_binding_is_an_address_on_a_port() {
        let raw = "Binding Table has 2 entries, 2 dynamic (limit 200000)\nCodes: L - Local, S - Static, ND - Neighbor Discovery, ARP - Address Resolution Protocol, DH4 - IPv4 DHCP\n\n    Network Layer Address                    Link Layer Address Interface  vlan prlvl  age    state     Time left        \n    DH4 10.10.0.101                              0210.0101.0001     Gi1/0/1    10   0024   181s     REACHABLE  141 s(79665 s)\n    ARP 10.20.0.7                                0220.0101.0009     Gi1/0/9    20   0005   12s      STALE      try 0 1200 s\n";
        let rows = ios_device_tracking(raw);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (
                rows[0]["ip"].as_str(),
                rows[0]["mac"].as_str(),
                rows[0]["interface"].as_str(),
                rows[0]["vlan"].as_str()
            ),
            (
                Some("10.10.0.101"),
                Some("0210.0101.0001"),
                Some("Gi1/0/1"),
                Some("10")
            )
        );
        assert_eq!(rows[1]["state"], "stale");
        let e = crate::tables::normalise("endpoint", &rows[0]);
        assert_eq!(
            (
                e.columns["mac"].as_str(),
                e.columns["ip"].as_str(),
                e.columns["port"].as_str(),
                e.columns["vlan"].as_str()
            ),
            ("0210.0101.0001", "10.10.0.101", "Gi1/0/1", "10")
        );
    }

    #[test]
    fn each_ap_names_the_switch_port_it_is_on() {
        let raw = "Number of neighbors: 1\n\nAP Name                          AP IP                                     Neighbor Name                              Neighbor IP        Neighbor Port\n-----------------------------------------------------------------\nAP-FL1-01                        10.80.0.11                                ACC-SW                                     10.255.70.2       Tw1/0/1     \n";
        let rows = iosxe_ap_lldp_neighbors(raw);
        assert_eq!(rows.len(), 1);
        let n = crate::tables::normalise("ap", &rows[0]);
        assert_eq!(
            (
                n.columns["ap_name"].as_str(),
                n.columns["nbr_switch"].as_str(),
                n.columns["nbr_port"].as_str(),
                n.columns["nbr_ip"].as_str()
            ),
            ("AP-FL1-01", "ACC-SW", "Tw1/0/1", "10.255.70.2")
        );
    }
}
