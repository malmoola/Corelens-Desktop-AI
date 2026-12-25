//! Resolving a neighbour that advertises no address.
//!
//! LLDP does not require a device to advertise a management address, and
//! plenty do not. On the network this was built against, a FortiSwitch is seen
//! on Gi0/9, named and classified correctly, and has nowhere to connect —
//! which no credential can fix.
//!
//! The switch that sees it does know. LLDP carries a chassis id, which is
//! usually a MAC, and the switch's own ARP table maps that MAC to an address:
//!
//! ```text
//! Chassis id: e81c.ba00.0002                      (LLDP, on Gi0/9)
//! 192.168.77.203  e81c.ba00.0002  ARPA  Vlan1     (show ip arp)
//! ```
//!
//! Both lines above are verbatim from that network, and together they are the
//! difference between a device drawn as an island and one that can be reached.

use std::collections::HashMap;
use std::net::Ipv4Addr;

/// A MAC reduced to twelve lowercase hex digits.
///
/// Written `e81c.ba00.0002` by Cisco, `e8:1c:ba:00:00:02` by nearly everyone
/// else, and `E8-1C-BA-00-00-02` by Windows. Comparing them as they arrive
/// finds nothing.
pub fn normalise_mac(raw: &str) -> Option<String> {
    let hex: String = raw
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    // Exactly twelve, or it is not a MAC — a hostname like "LABDESKTOP01"
    // survives the filter above as "abde01" and must not be treated as one.
    (hex.len() == 12 && raw.chars().any(|c| c == ':' || c == '.' || c == '-')).then_some(hex)
}

/// Whether a MAC is a virtual router's: the address a group of routers
/// answers on together, which no one box owns and no maker made. Which
/// addresses those are is [`crate::oui::virtual_router`]'s to say (VRRP,
/// HSRP and GLBP).
pub fn is_virtual_router_mac(mac: &str) -> bool {
    crate::oui::virtual_router(mac).is_some()
}

/// MAC to address, from `show ip arp`.
///
/// Column order differs between IOS and NX-OS, so each line is read by finding
/// the first thing that parses as an address and the first that parses as a
/// MAC, rather than by position.
///
/// When one MAC answers for several addresses, the first one listed is kept.
/// That is right for a caller with nothing better to go on; a crawl has
/// something better, and uses [`parse_arp_table_near`].
pub fn parse_arp_table(out: &str) -> HashMap<String, String> {
    parse_arp_table_near(out, None, |_| false)
}

/// MAC to address, choosing well when a MAC has more than one.
///
/// A router or a firewall routing between VLANs answers ARP for every one of
/// them from a single MAC, and that is exactly the device a crawl most wants
/// an address for. "First wins" kept whichever the table happened to list
/// first — on a real switch, an address on a subnet the crawl was
/// never pointed at, while the gateway's own address, on the subnet it was,
/// was thrown away.
///
/// So, in order: an address `inside` the crawl's limit beats one outside it;
/// then the one sharing more leading bits with `near`, the device being
/// visited, because that is the address on its own network; and only then the
/// first listed. Every step is deterministic, so the same table always gives
/// the same answer.
pub fn parse_arp_table_near(
    out: &str,
    near: Option<Ipv4Addr>,
    inside: impl Fn(Ipv4Addr) -> bool,
) -> HashMap<String, String> {
    let rank = |ip: Ipv4Addr| {
        let shared = near.map_or(0, |n| (u32::from(ip) ^ u32::from(n)).leading_zeros());
        (inside(ip), shared)
    };
    every_address(out)
        .into_iter()
        .map(|(mac, ips)| {
            // Strictly better only, so a tie keeps the one listed first.
            let mut best = ips[0];
            for &ip in &ips[1..] {
                if rank(ip) > rank(best) {
                    best = ip;
                }
            }
            (mac, best.to_string())
        })
        .collect()
}

/// MAC to every address it answered for, from `show ip arp`, each once.
pub fn parse_arp_table_all(out: &str) -> HashMap<String, Vec<Ipv4Addr>> {
    every_address(out).into_iter().collect()
}

/// The virtual router's addresses a device answers for itself, from its own
/// `show ip arp`: IOS lists its own addresses with a dash where a learned
/// one has its age, and the one a group of routers shares (HSRP, VRRP, GLBP)
/// under the group's MAC, on the router that answers for the group.
pub fn own_virtual_addresses(out: &str) -> Vec<Ipv4Addr> {
    out.lines()
        .filter(|line| line.split_whitespace().any(|t| t == "-"))
        .flat_map(every_address)
        .filter(|(mac, _)| is_virtual_router_mac(mac))
        .flat_map(|(_, ips)| ips)
        .collect()
}

/// Of the addresses one MAC answered for, the one to reach the device on
/// and the others, lowest first. Inside the crawl's limit beats outside;
/// then the one sharing more leading bits with `near`, the device whose
/// table it is (its own management network); then the lowest address, so
/// the same tables give the same answer whatever order they were read in.
pub fn choose_address(
    ips: &[Ipv4Addr],
    near: Option<Ipv4Addr>,
    inside: impl Fn(Ipv4Addr) -> bool,
) -> Option<(Ipv4Addr, Vec<Ipv4Addr>)> {
    let rank = |ip: Ipv4Addr| {
        let shared = near.map_or(0, |n| (u32::from(ip) ^ u32::from(n)).leading_zeros());
        (inside(ip), shared, std::cmp::Reverse(ip))
    };
    let chosen = ips.iter().copied().max_by_key(|ip| rank(*ip))?;
    let mut rest: Vec<Ipv4Addr> = ips.iter().copied().filter(|ip| *ip != chosen).collect();
    rest.sort();
    rest.dedup();
    Some((chosen, rest))
}

/// Every address each MAC answered for, in the order the table gave them.
fn every_address(out: &str) -> Vec<(String, Vec<Ipv4Addr>)> {
    let mut seen: Vec<(String, Vec<Ipv4Addr>)> = Vec::new();
    for line in out.lines() {
        let mut ip: Option<Ipv4Addr> = None;
        let mut mac: Option<String> = None;
        for token in line.split_whitespace() {
            if ip.is_none() {
                if let Ok(v) = token.parse::<Ipv4Addr>() {
                    // 0.0.0.0 and the broadcast address are not somewhere a
                    // device can be reached.
                    if !v.is_unspecified() && !v.is_broadcast() {
                        ip = Some(v);
                        continue;
                    }
                }
            }
            if mac.is_none() {
                if let Some(m) = normalise_mac(token) {
                    mac = Some(m);
                }
            }
        }
        if let (Some(ip), Some(mac)) = (ip, mac) {
            match seen.iter_mut().find(|(m, _)| *m == mac) {
                Some((_, ips)) if ips.contains(&ip) => {}
                Some((_, ips)) => ips.push(ip),
                None => seen.push((mac, vec![ip])),
            }
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_virtual_routers_mac_is_known_by_its_block() {
        for mac in [
            "00:00:5e:00:01:6b",
            "0000.5e00.0201",
            "00-00-0C-07-AC-0A",
            "00000c9ff00a",
            "0007.b400.0102",
        ] {
            assert!(super::is_virtual_router_mac(mac), "{mac}");
        }
        // The same registry block's documentation range, a real interface's
        // address and a broken value are not.
        for mac in [
            "00:00:5e:00:53:22",
            "02:5e:00:00:00:01",
            "00:00:0c:11:22:33",
            "00005e0001",
        ] {
            assert!(!super::is_virtual_router_mac(mac), "{mac}");
        }
    }

    use super::*;

    /// Verbatim from a Catalyst 2960CX, trimmed.
    const IOS: &str = r#"
Protocol  Address          Age (min)  Hardware Addr   Type   Interface
Internet  192.168.77.1            0   ac71.2e00.0004  ARPA   Vlan1
Internet  192.168.77.7            -   cc7f.7500.0003  ARPA   Vlan1
Internet  192.168.77.112          0   74ac.b900.0005  ARPA   Vlan1
Internet  192.168.77.203          0   e81c.ba00.0002  ARPA   Vlan1
"#;

    /// NX-OS puts the columns in a different order and has no Protocol column.
    const NXOS: &str = r#"
IP ARP Table for context default
Total number of entries: 2
Address         Age       MAC Address     Interface       Flags
10.1.1.1        00:02:31  0011.2233.4455  Ethernet1/1
10.1.1.2        00:14:02  0011.2233.4456  Ethernet1/2
"#;

    #[test]
    fn reads_an_ios_arp_table() {
        let map = parse_arp_table(IOS);
        assert_eq!(map.len(), 4, "{map:?}");
        // The entry this whole module exists for.
        assert_eq!(
            map.get("e81cba000002").map(String::as_str),
            Some("192.168.77.203")
        );
        assert_eq!(
            map.get("74acb9000005").map(String::as_str),
            Some("192.168.77.112")
        );
    }

    #[test]
    fn reads_nxos_where_the_columns_are_in_another_order() {
        // Position-based parsing would take "00:02:31" for the MAC.
        let map = parse_arp_table(NXOS);
        assert_eq!(
            map.get("001122334455").map(String::as_str),
            Some("10.1.1.1")
        );
        assert_eq!(
            map.get("001122334456").map(String::as_str),
            Some("10.1.1.2")
        );
        assert_eq!(
            map.len(),
            2,
            "the age column must not be read as a MAC: {map:?}"
        );
    }

    #[test]
    fn a_hostname_is_not_a_mac() {
        // A chassis id is often a name. "LABDESKTOP01" filters down to "abde01",
        // and a device whose chassis id is a name has no MAC to look up.
        assert_eq!(normalise_mac("LABDESKTOP01"), None);
        assert_eq!(normalise_mac("S000TESTSERIAL00"), None);
        assert_eq!(normalise_mac(""), None);
        // Twelve hex digits with no separator is a serial as often as a MAC,
        // and guessing wrong points a crawl at the wrong device.
        assert_eq!(normalise_mac("e81cba000002"), None);
    }

    #[test]
    fn the_three_ways_of_writing_a_mac_agree() {
        let want = Some("e81cba000002".to_string());
        assert_eq!(normalise_mac("e81c.ba00.0002"), want);
        assert_eq!(normalise_mac("e8:1c:ba:00:00:02"), want);
        assert_eq!(normalise_mac("E8-1C-BA-00-00-02"), want);
    }

    #[test]
    fn a_header_row_yields_nothing() {
        assert!(
            parse_arp_table("Protocol  Address  Age (min)  Hardware Addr  Type  Interface")
                .is_empty()
        );
        assert!(parse_arp_table("").is_empty());
    }

    #[test]
    fn an_incomplete_entry_is_skipped() {
        // A pending ARP entry has no hardware address.
        let out = "Internet  192.168.77.9           0   Incomplete      ARPA   Vlan1";
        assert!(parse_arp_table(out).is_empty());
    }
    /// The shape of a real gateway's table with every value
    /// invented. A firewall routing between VLANs answers ARP for all
    /// of them from one MAC, and the table lists the other subnet first. "First
    /// wins" kept that one and threw away the gateway — the address the
    /// crawl went looking for, on the subnet it was pointed at.
    const ROUTER_ON_MANY_VLANS: &str = "\
  IP Address       MAC Address       Type    Port
  ---------------  ----------------- ------- ----
  198.51.100.254   aabbcc-001122     dynamic Trk1
  192.0.2.1        aabbcc-001122     dynamic Trk1
  192.0.2.3        ddeeff-334455     dynamic 1/4
";

    #[test]
    fn a_router_keeps_the_address_the_crawl_can_use() {
        let visiting: Ipv4Addr = "192.0.2.10".parse().unwrap();
        let limit_is_192_0_2 = |ip: Ipv4Addr| ip.octets()[..3] == [192, 0, 2];
        let map = parse_arp_table_near(ROUTER_ON_MANY_VLANS, Some(visiting), limit_is_192_0_2);
        assert_eq!(
            map.get("aabbcc001122").map(String::as_str),
            Some("192.0.2.1")
        );
        // A MAC with one address is untouched.
        assert_eq!(
            map.get("ddeeff334455").map(String::as_str),
            Some("192.0.2.3")
        );
    }

    #[test]
    fn with_no_subnet_limit_the_nearer_address_wins() {
        // Nothing narrows the crawl, so every address is "inside". The one
        // sharing more of its leading bits with the device being visited is
        // on the same network as it, and is the one that can be reached.
        let visiting: Ipv4Addr = "192.0.2.10".parse().unwrap();
        let map = parse_arp_table_near(ROUTER_ON_MANY_VLANS, Some(visiting), |_| true);
        assert_eq!(
            map.get("aabbcc001122").map(String::as_str),
            Some("192.0.2.1")
        );
    }

    /// A switch answering on two VLANs, as a Catalyst's table lists a
    /// Juniper EX's chassis MAC (documentation values). Every address is
    /// kept; the one chosen does not depend on the order the table gave.
    #[test]
    fn every_address_of_a_mac_is_kept_and_one_chosen_whatever_the_order() {
        let table = "\
Internet  198.51.100.31           1   0200.5e00.532a  ARPA   Vlan11
Internet  192.0.2.32             85   0200.5e00.532a  ARPA   Vlan110
";
        let all = parse_arp_table_all(table);
        let ips = all.get("02005e00532a").expect("the MAC");
        assert_eq!(ips.len(), 2);
        let a: Ipv4Addr = "192.0.2.32".parse().unwrap();
        let b: Ipv4Addr = "198.51.100.31".parse().unwrap();
        // Near the visited switch's own address.
        let near: Ipv4Addr = "192.0.2.10".parse().unwrap();
        assert_eq!(
            choose_address(ips, Some(near), |_| true),
            Some((a, vec![b]))
        );
        // Inside the crawl's limit beats nearness.
        assert_eq!(
            choose_address(ips, Some(near), |ip| ip == b),
            Some((b, vec![a]))
        );
        // Nothing to go on: the lowest, in either order.
        assert_eq!(choose_address(&[b, a], None, |_| false), Some((a, vec![b])));
        assert_eq!(choose_address(&[a, b], None, |_| false), Some((a, vec![b])));
        assert_eq!(choose_address(&[], None, |_| false), None);
    }

    #[test]
    fn with_nothing_to_go_on_the_first_still_wins() {
        // No device address and no limit: the old rule, unchanged, so every
        // caller that never had a preference behaves exactly as before.
        let map = parse_arp_table(ROUTER_ON_MANY_VLANS);
        assert_eq!(
            map.get("aabbcc001122").map(String::as_str),
            Some("198.51.100.254")
        );
    }
}
