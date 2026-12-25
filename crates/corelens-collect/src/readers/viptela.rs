//! Cisco SD-WAN vEdge (Viptela): `show system status` and `show ip route`.
//!
//! **Built from Cisco's SD-WAN command reference**, not met on a router
//! here: `verified: docs` until a capture. ntc-templates has no template
//! for either.

use serde_json::{json, Map, Value};

/// `show system status`: the release, the model, the chassis's serial
/// number and the uptime, each beside its label.
pub fn system_status(raw: &str) -> Vec<Value> {
    let mut m = Map::new();
    for line in raw.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let field = match key.trim() {
            "Version" => "os_version",
            "Model name" => "model",
            "Chassis serial number" => "serial",
            "System uptime" => "uptime",
            "Personality" => "personality",
            _ => continue,
        };
        let value = value.trim();
        if !value.is_empty() && !m.contains_key(field) {
            m.insert(field.into(), json!(value));
        }
    }
    if m.is_empty() {
        return Vec::new();
    }
    vec![Value::Object(m)]
}

/// `show ip route`: under its rule, a line for each next hop with eleven
/// cells, `-` where one says nothing: VPN, prefix, protocol, its sub-type,
/// the interface, the address, the VPN of the next hop, the far TLOC's
/// address, colour and encapsulation, and the status, in which `S` is a
/// route the router uses. A VPN is the platform's word for a VRF.
pub fn ip_route(raw: &str) -> Vec<Value> {
    raw.lines()
        .skip_while(|l| !l.starts_with("-----"))
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 11 || f[0].parse::<u32>().is_err() || !f[1].contains('/') {
                return None;
            }
            if !f[10].split(',').any(|s| s == "S") {
                return None;
            }
            let given = |i: usize| Some(f[i]).filter(|v| *v != "-");
            let mut m = Map::new();
            m.insert("vrf".into(), json!(f[0]));
            m.insert("prefix".into(), json!(f[1]));
            m.insert("protocol".into(), json!(f[2]));
            if let Some(out) = given(4) {
                m.insert("interface".into(), json!(out));
            }
            // Over the overlay the next hop is the far TLOC.
            if let Some(hop) = given(5).or_else(|| given(7)) {
                m.insert("next_hop".into(), json!(hop));
            }
            for (i, key) in [(3, "sub_type"), (8, "color"), (9, "encap")] {
                if let Some(v) = given(i) {
                    m.insert(key.into(), json!(v));
                }
            }
            Some(Value::Object(m))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    //! Layouts from Cisco's command reference, documentation addresses.
    use super::*;

    #[test]
    fn a_vedge_names_its_model_release_and_serial() {
        assert_eq!(
            system_status("\nViptela (tm) vedge Operating System Software\nCopyright (c) 2013-2023 by Viptela, Inc.\nController Compatibility: 20.6\nVersion: 20.6.4\nBuild: 25\n\nSystem state:            GREEN. All daemons up\nSystem uptime:           41 days 02 hrs 11 min 09 sec\n\nPersonality:             vedge\nModel name:              vedge-2000\nvManaged:                true\nChassis serial number:   FAKE00001\n"),
            vec![
                json!({"os_version": "20.6.4", "uptime": "41 days 02 hrs 11 min 09 sec", "personality": "vedge", "model": "vedge-2000", "serial": "FAKE00001"})
            ]
        );
    }

    #[test]
    fn the_routes_in_use_are_read_with_their_vpn() {
        let rows = ip_route("Codes Status flags:\n  F -> fib, S -> selected, I -> inactive,\n\n                                            PROTOCOL  NEXTHOP     NEXTHOP          NEXTHOP\nVPN    PREFIX              PROTOCOL         SUB TYPE  IF NAME     ADDR             VPN      TLOC IP          COLOR            ENCAP  STATUS\n---------------------------------------------------------------------------------------------------------------------------------------------\n0      0.0.0.0/0           static           -         ge0/0       192.0.2.1        -        -                -                -      F,S\n1      198.51.100.0/24     omp              -         -           -                -        203.0.113.9      biz-internet     ipsec  F,S\n1      198.51.100.0/24     ospf             IA        ge0/1       192.0.2.9        -        -                -                -      -\n");
        assert_eq!(
            rows,
            vec![
                json!({"vrf": "0", "prefix": "0.0.0.0/0", "protocol": "static", "interface": "ge0/0", "next_hop": "192.0.2.1"}),
                json!({"vrf": "1", "prefix": "198.51.100.0/24", "protocol": "omp", "next_hop": "203.0.113.9", "color": "biz-internet", "encap": "ipsec"}),
            ]
        );
    }
}
