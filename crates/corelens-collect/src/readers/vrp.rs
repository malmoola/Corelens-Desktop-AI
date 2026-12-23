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

#[cfg(test)]
mod tests {
    use super::*;

    fn col<'a>(r: &'a Value, k: &str) -> &'a str {
        r.get(k).and_then(Value::as_str).unwrap_or("")
    }

    /// Comware 7, MSTP, in the layout of H3C's command reference; the
    /// values invented. The port's own identifier is its `Port ID`, which
    /// need not match the number in its header.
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
}
