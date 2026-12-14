//! Each port's setup, read from a switch's running configuration: the
//! access and voice VLANs, whether 802.1X, MAB and port security are on,
//! and the description. IOS and IOS-XE first; Arista EOS writes most of
//! the same words and is read the same way.

use std::collections::BTreeMap;

use crate::model::PortConfig;

/// The ports of one configuration, by interface name as the configuration
/// writes it (`GigabitEthernet1/0/5`).
pub fn from_running_config(raw: &str) -> BTreeMap<String, PortConfig> {
    let mut out: BTreeMap<String, PortConfig> = BTreeMap::new();
    let mut current: Option<(String, PortConfig)> = None;
    let flush = |cur: &mut Option<(String, PortConfig)>, out: &mut BTreeMap<String, PortConfig>| {
        if let Some((name, cfg)) = cur.take() {
            out.insert(name, cfg);
        }
    };
    for line in raw.replace("\r\n", "\n").lines() {
        if let Some(name) = line.strip_prefix("interface ") {
            flush(&mut current, &mut out);
            let name = name.trim();
            // Only ports: an SVI, a loopback or a tunnel has no device plugged into it.
            let lower = name.to_ascii_lowercase();
            if [
                "vlan",
                "loopback",
                "tunnel",
                "port-channel",
                "bdi",
                "nve",
                "null",
                "management",
            ]
            .iter()
            .any(|p| lower.starts_with(p))
            {
                continue;
            }
            current = Some((name.to_string(), PortConfig::default()));
            continue;
        }
        if !line.starts_with(' ') {
            flush(&mut current, &mut out);
            continue;
        }
        let Some((_, cfg)) = current.as_mut() else {
            continue;
        };
        let t = line.trim();
        let words: Vec<&str> = t.split_whitespace().collect();
        match words[..] {
            ["description", ..] => cfg.description = t["description".len()..].trim().to_string(),
            ["switchport", "mode", mode, ..] => cfg.mode = mode.to_string(),
            ["switchport", "access", "vlan", v] => cfg.access_vlan = Some(v.to_string()),
            ["switchport", "voice", "vlan", v] | ["switchport", "phone", "vlan", v] => {
                // `switchport voice vlan dot1p` and `untagged` name no VLAN.
                if v.chars().all(|c| c.is_ascii_digit()) {
                    cfg.voice_vlan = Some(v.to_string());
                }
            }
            ["dot1x", "pae", "authenticator"] | ["dot1x", "port-control", "auto"] => {
                cfg.dot1x = Some(true)
            }
            ["authentication", "port-control", "auto"]
            | ["access-session", "port-control", "auto"] => {
                // The port asks; whether by 802.1X or MAB the lines beside it say.
                cfg.dot1x.get_or_insert(false);
            }
            ["mab", ..] | ["dot1x", "mac", "based", "authentication", ..] => cfg.mab = Some(true),
            ["switchport", "port-security"] | ["switchport", "port-security", "maximum", ..] => {
                cfg.port_security = Some(true)
            }
            ["shutdown"] => cfg.status = "disabled".into(),
            _ => {}
        }
    }
    flush(&mut current, &mut out);
    for cfg in out.values_mut() {
        if cfg.mab.is_none() && cfg.dot1x.is_some() {
            cfg.mab = Some(false);
        }
        if cfg.access_vlan.is_none() && cfg.mode == "access" {
            // An access port with no VLAN line is in VLAN 1.
            cfg.access_vlan = Some("1".into());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_ports_with_voice_dot1x_and_mab_and_a_plain_one() {
        let raw = "!\ninterface Vlan10\n ip address 192.0.2.1 255.255.255.0\n!\ninterface GigabitEthernet1/0/5\n description TEST-DESK-1\n switchport access vlan 10\n switchport mode access\n switchport voice vlan 20\n authentication port-control auto\n mab\n dot1x pae authenticator\n spanning-tree portfast\n!\ninterface GigabitEthernet1/0/6\n switchport mode access\n switchport port-security\n!\ninterface GigabitEthernet1/0/48\n switchport mode trunk\n shutdown\nend\n";
        let ports = from_running_config(raw);
        assert!(!ports.contains_key("Vlan10"));
        let p5 = &ports["GigabitEthernet1/0/5"];
        assert_eq!(p5.description, "TEST-DESK-1");
        assert_eq!(
            (
                p5.mode.as_str(),
                p5.access_vlan.as_deref(),
                p5.voice_vlan.as_deref()
            ),
            ("access", Some("10"), Some("20"))
        );
        assert_eq!((p5.dot1x, p5.mab), (Some(true), Some(true)));
        let p6 = &ports["GigabitEthernet1/0/6"];
        assert_eq!(
            (p6.access_vlan.as_deref(), p6.port_security, p6.dot1x),
            (Some("1"), Some(true), None)
        );
        assert_eq!(ports["GigabitEthernet1/0/48"].status, "disabled");
    }

    #[test]
    fn mab_alone_is_not_802_1x() {
        let raw = "interface GigabitEthernet1/0/7\n switchport mode access\n access-session port-control auto\n mab\n";
        let p = &from_running_config(raw)["GigabitEthernet1/0/7"];
        assert_eq!((p.dot1x, p.mab), (Some(false), Some(true)));
    }
}
