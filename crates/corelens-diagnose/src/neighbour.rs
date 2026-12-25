//! What a neighbour heard over CDP or LLDP is: a switch, which other hosts
//! may be behind and a ring may go through, or a phone, an access point, a
//! router or a host, which neither is so of.

use std::collections::BTreeMap;

use crate::analyses::{get, is_access_point};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// It says it bridges.
    Switch,
    /// A router: what is learned on the port is its own address, or stands
    /// for one beyond it.
    Router,
    /// A phone, an access point, a hypervisor or a host.
    Other,
    /// It does not say: Junos's short table has the name alone, and a
    /// neighbour may leave its capabilities out.
    Unsaid,
}

/// The kind of the neighbour in one row of `neighbors`: by its platform and
/// its name where they tell, then by the capabilities it announces, which
/// CDP writes as words (`Router Switch IGMP`) and LLDP as words or as the
/// standard's letters (`B,R`).
pub(crate) fn kind(row: &BTreeMap<String, String>) -> Kind {
    let platform = get(row, "platform").to_ascii_uppercase();
    // A hypervisor announces its virtual switch, which never passes a frame
    // from one of the machine's cables to another.
    if is_access_point(&platform) || platform.contains("PHONE") || platform.contains("VMWARE") {
        return Kind::Other;
    }
    // A Cisco phone or analogue adapter goes by its MAC address.
    let name = get(row, "remote").trim().to_ascii_uppercase();
    let is_mac = |s: &str| s.len() == 12 && s.chars().all(|c| c.is_ascii_hexdigit());
    if ["SEP", "ATA"]
        .iter()
        .any(|p| name.strip_prefix(p).is_some_and(is_mac))
    {
        return Kind::Other;
    }
    let caps = get(row, "capabilities").to_ascii_lowercase();
    let has = |words: &[&str]| {
        caps.split([' ', ',', ';'])
            .any(|c| words.contains(&c.trim()))
    };
    if has(&[
        "t",
        "telephone",
        "phone",
        "w",
        "wlan",
        "wlan-ap",
        "trans-bridge",
    ]) {
        Kind::Other
    } else if has(&["b", "bridge", "switch"]) {
        Kind::Switch
    } else if has(&["r", "router"]) {
        Kind::Router
    } else if has(&["s", "station", "host", "c", "docsis"]) {
        Kind::Other
    } else {
        Kind::Unsaid
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_neighbour_is_a_switch_only_where_it_says_it_bridges() {
        let of = |remote: &str, platform: &str, capabilities: &str| {
            kind(&BTreeMap::from([
                ("remote".to_string(), remote.to_string()),
                ("platform".to_string(), platform.to_string()),
                ("capabilities".to_string(), capabilities.to_string()),
            ]))
        };
        for (remote, platform, capabilities, is) in [
            ("SW-1", "cisco WS-C2960-8TC-L", "Switch IGMP", Kind::Switch),
            (
                "SW-1",
                "cisco C9300-48P",
                "Router Switch IGMP",
                Kind::Switch,
            ),
            ("SW-1", "", "B,R", Kind::Switch),
            ("SW-1", "", "Bridge, Router", Kind::Switch),
            (
                "SEP0200AABBCC01",
                "Cisco IP Phone 8841",
                "Host Phone Two-port Mac Relay",
                Kind::Other,
            ),
            // Junos: the name alone.
            ("SEP0200AABBCC01", "", "", Kind::Other),
            ("SW-1", "", "", Kind::Unsaid),
            ("SEPARATOR-1", "", "", Kind::Unsaid),
            ("deskphone", "", "B,T", Kind::Other),
            (
                "AP-1",
                "cisco AIR-AP2802I-B-K9",
                "Router Trans-Bridge",
                Kind::Other,
            ),
            ("AP-2", "", "B,W", Kind::Other),
            ("R-1", "cisco ISR4331/K9", "Router IGMP", Kind::Router),
            ("esx-1", "VMware ESX", "Switch", Kind::Other),
            ("pc-1", "", "S", Kind::Other),
        ] {
            assert_eq!(
                of(remote, platform, capabilities),
                is,
                "{remote} {platform} {capabilities}"
            );
        }
    }
}
