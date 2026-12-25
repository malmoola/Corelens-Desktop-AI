//! Which way is out.
//!
//! Traffic direction on the diagram could come from CEF or the forwarding
//! table, but only if that is not too heavy to pull. A full forwarding
//! table *is* too much: it is large, slow to pull, and
//! almost every line of it is irrelevant to a picture of the network.
//!
//! The question a diagram actually asks is narrower — *which neighbour does
//! this device send unknown traffic to* — and that is one line: the default
//! route. Resolve that next hop to a device the crawl already reached and
//! every link between them has a direction; chain those and the result is the
//! path an operator draws by hand, host to access to distribution to core to
//! firewall to the ISP.
//!
//! **Written against captured output**, per the project's rule,
//! and unlike the stacking parsers. Both Cisco forms below came from
//! `LAB-CORE-SW1`, a WS-C2960CX running 15.2(7)E, on 2026-09-12.

use std::net::Ipv4Addr;

/// The commands worth asking, cheapest first.
///
/// `show ip route 0.0.0.0` is the precise question and is answered even when
/// the routing table is enormous. The piped form is the fallback for
/// platforms that will not take an address argument.
pub fn commands_for(platform_hint: &str) -> &'static [&'static str] {
    let p = platform_hint.to_ascii_lowercase();
    if p.contains("forti") {
        &[
            "get router info routing-table details 0.0.0.0",
            "get router info routing-table all",
        ]
    } else if p.contains("pan-os") {
        &["show routing route"]
    } else if p.contains("cumulus") {
        // NVUE's RIB for the one route on Cumulus 5, NCLU's on 4,
        // and the kernel's `default via` on either.
        &[
            "nv show vrf default router rib ipv4 route 0.0.0.0/0 -o json",
            "net show route 0.0.0.0/0",
            "ip route show default",
        ]
    } else if p.contains("comware") || p.contains("huawei") {
        &["display ip routing-table"]
    } else if p.contains("routeros") {
        &["/ip route print without-paging"]
    } else if ["aireos", "aruba controller", "onyx"]
        .iter()
        .any(|h| p.contains(h))
    {
        // No parser for the table yet, so nothing is asked.
        &[]
    } else if p.contains("unifi") {
        // Its gateway is in what it reports to its controller, which the
        // crawl has already read.
        &[]
    } else if p.contains("cisco asa") || p.contains("gaia") {
        &["show route"]
    } else if p.contains("aruba") || p.contains("aos-cx") {
        &["show ip route 0.0.0.0/0", "show ip route"]
    } else if p.contains("junos") || p.contains("juniper") {
        &["show route 0.0.0.0/0"]
    } else {
        &["show ip route 0.0.0.0", "show ip route | include 0.0.0.0"]
    }
}

/// The next hop a device sends unknown traffic to, if it has one.
///
/// Reads every shape seen so far and takes the first address that is a
/// plausible next hop. Deliberately forgiving about the surrounding words,
/// because the words differ per platform and the address does not.
///
/// **What it must not do** is return the *destination*. Every one of these
/// outputs contains `0.0.0.0` as the thing being routed, and a parser that
/// grabbed the first address on the line would report that a switch sends its
/// traffic to 0.0.0.0 — which would point every arrow on the diagram at
/// nothing. That is why `0.0.0.0` and its mask are excluded explicitly.
pub fn parse_default_route(output: &str) -> Option<Ipv4Addr> {
    // AOS-CX's listing — `0.0.0.0/0, vrf default` and a `via` per hop.
    if crate::arubacx::is_route_listing(output) {
        return crate::arubacx::parse_routes_by_vrf(output)
            .into_iter()
            .find(|(vrf, r)| vrf == "default" && r.prefix == "0.0.0.0/0")
            .and_then(|(_, r)| r.next_hops.into_iter().find_map(|h| h.parse().ok()));
    }
    // NVUE's JSON, and the kernel's `default via …`.
    if crate::nvue::json_of(output).is_some() || output.trim_start().starts_with("default ") {
        return crate::nvue::default_next_hop(output);
    }
    for line in output.lines() {
        let l = line.trim();
        let low = l.to_ascii_lowercase();

        // IOS: "Gateway of last resort is 192.168.77.1 to network 0.0.0.0"
        if let Some(rest) = low.strip_prefix("gateway of last resort is ") {
            if rest.starts_with("not set") {
                continue;
            }
            if let Some(ip) = first_usable_address(rest) {
                return Some(ip);
            }
        }

        // IOS on a switch that does not route: "Default gateway is
        // 192.0.2.1", where a router prints its table. One with none
        // set says "Default gateway is not set".
        if let Some(rest) = low.strip_prefix("default gateway is ") {
            if let Some(ip) = first_usable_address(rest) {
                return Some(ip);
            }
            continue;
        }

        // IOS: "S*    0.0.0.0/0 [1/0] via 192.168.77.1"
        // FortiOS: "S*   0.0.0.0/0 [10/0] via 192.168.77.1, wan1"
        // AOS-CX and others word it the same way.
        // Only on a line that is the default route's: one that names the
        // prefix, as `0.0.0.0/0` or with its mask (an ASA), or is the
        // kernel's `default via`. The `via` of the first route in a table
        // was once taken whatever it was a route to, and a device with no
        // default route was given one.
        let the_default = low.contains("0.0.0.0/0")
            || low.contains("0.0.0.0 0.0.0.0")
            || low.starts_with("default ");
        if let Some(at) = low.find(" via ").filter(|_| the_default) {
            if let Some(ip) = first_usable_address(&l[at + 5..]) {
                return Some(ip);
            }
        }

        // A table row with no `via` — PAN-OS, Comware, Huawei
        // and RouterOS print `0.0.0.0/0  <next hop>  …` — the first usable
        // address after the prefix.
        if let Some(at) = low.find("0.0.0.0/0") {
            if let Some(ip) = first_usable_address(&l[at + "0.0.0.0/0".len()..]) {
                return Some(ip);
            }
        }

        // IOS: the descriptor block under `show ip route 0.0.0.0`, where the
        // chosen path is starred:
        //   Routing Descriptor Blocks:
        //   * 192.168.77.1
        if let Some(rest) = l.strip_prefix('*') {
            if let Some(ip) = first_usable_address(rest) {
                return Some(ip);
            }
        }
    }
    None
}

/// One next hop of a device's default route, and the interface the device
/// says traffic for it leaves by, where it says.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultNextHop {
    pub address: String,
    pub interface: Option<String>,
}

/// Adds a next hop to a list that holds each once. One already there
/// keeps its place, and takes the interface where it had none.
fn keep(hops: &mut Vec<DefaultNextHop>, address: &str, interface: Option<String>) {
    let address = address.trim();
    if address.is_empty() {
        return;
    }
    match hops.iter_mut().find(|h| h.address == address) {
        Some(known) => {
            if known.interface.is_none() {
                known.interface = interface;
            }
        }
        None => hops.push(DefaultNextHop {
            address: address.to_string(),
            interface,
        }),
    }
}

/// The paths under `Routing entry for 0.0.0.0/0`, each a starred line.
///
/// A FortiGate with two providers answers `get router info routing-table
/// details 0.0.0.0` (captured on FortiOS 7.6, the addresses here invented):
///
/// ```text
/// Routing entry for 0.0.0.0/0
///   Known via "static", distance 1, metric 0, best
///   * vrf 0 203.0.113.1, via wan1, origin 2
///   * vrf 0 198.51.100.1, via wan2, origin 2
/// ```
///
/// IOS stars its path the same way under `Routing Descriptor Blocks:`,
/// with no interface on the line captured from it.
fn entry_legs(output: &str) -> Vec<(String, Option<String>)> {
    let mut legs = Vec::new();
    let mut inside = false;
    for line in output.lines() {
        let l = line.trim();
        if let Some(entry) = l.strip_prefix("Routing entry for ") {
            inside = entry.starts_with("0.0.0.0/0");
            continue;
        }
        let Some(path) = l.strip_prefix('*').filter(|_| inside) else {
            continue;
        };
        let Some(hop) = first_usable_address(path) else {
            continue;
        };
        let interface = path
            .split_once(", via ")
            .and_then(|(_, after)| after.split([',', ' ']).next())
            .filter(|w| !w.is_empty() && w.parse::<std::net::IpAddr>().is_err())
            .map(str::to_string);
        legs.push((hop.to_string(), interface));
    }
    legs
}

/// Where a row of a reply keeps that gateway. It is no route: the switch
/// holds no table, and sends its own packets there as a host does.
pub const STATED_GATEWAY: &str = "default_gateway";

/// The gateway a switch that does not route is set with, where a reply
/// states it as that: IOS answers `show ip route` with `Default gateway is
/// 192.0.2.1`, ArubaOS-Switch's `show ip` has a `Default Gateway :` line,
/// and a Cisco small business switch's `show ip interface` a table of its
/// own under `Gateway IP Address  Activity status  Type`. Never the next
/// hop of a routing table's default route, and never of an ArubaOS-Switch
/// that says `IP Routing : Enabled`, which leaves the setting aside.
pub fn stated_gateway(output: &str) -> Option<Ipv4Addr> {
    let first_address = |text: &str| -> Option<Ipv4Addr> {
        let ip: Ipv4Addr = text.split_whitespace().next()?.parse().ok()?;
        (!ip.is_unspecified()).then_some(ip)
    };
    let routes = output.lines().any(|l| {
        l.split_once(':').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("ip routing") && v.trim().eq_ignore_ascii_case("enabled")
        })
    });
    if routes {
        return None;
    }
    let mut lines = output.lines().map(str::trim);
    while let Some(line) = lines.next() {
        let low = line.to_ascii_lowercase();
        if let Some(rest) = low.strip_prefix("default gateway") {
            let rest = rest.trim_start();
            let value = rest.strip_prefix("is ").or_else(|| rest.strip_prefix(':'));
            if let Some(ip) = value.and_then(first_address) {
                return Some(ip);
            }
        } else if low.starts_with("gateway ip address") && low.contains("activity status") {
            return lines
                .find(|l| !l.is_empty() && !l.starts_with('-'))
                .and_then(first_address);
        }
    }
    None
}

/// Every next hop of the default route in a reply to one of
/// [`commands_for`], each with its own interface where its line names
/// one. The first is the one [`parse_default_route`] gives, so a device's
/// one default next hop is what it always was; two providers at equal cost
/// are two entries. Empty where there is no default route.
pub fn parse_default_routes(output: &str) -> Vec<DefaultNextHop> {
    let Some(first) = parse_default_route(output).or_else(|| stated_gateway(output)) else {
        return Vec::new();
    };
    let mut hops = Vec::new();
    keep(&mut hops, &first.to_string(), None);
    for (address, interface) in entry_legs(output)
        .into_iter()
        .chain(crate::routes::default_route_legs(output))
    {
        keep(&mut hops, &address, interface);
    }
    hops
}

/// Every next hop of a device's default route, from all that was read of
/// it: the one next hop the device is known by first, then what the reply
/// to the default-route question listed, then the routing table's own
/// paths, and last the next hops of the table's default route as its rows
/// were kept, which have the route's interface only where the route has
/// that one next hop. Each address once.
pub fn all_next_hops(
    first: Option<&str>,
    said: Vec<DefaultNextHop>,
    table: Vec<DefaultNextHop>,
    routes: &[crate::routes::Route],
) -> Vec<DefaultNextHop> {
    let mut hops = Vec::new();
    if let Some(first) = first {
        keep(&mut hops, first, None);
    }
    for hop in said.into_iter().chain(table) {
        keep(&mut hops, &hop.address, hop.interface);
    }
    for route in routes.iter().filter(|r| r.prefix == "0.0.0.0/0") {
        for hop in &route.next_hops {
            keep(
                &mut hops,
                hop,
                route
                    .interface
                    .clone()
                    .filter(|_| route.next_hops.len() == 1),
            );
        }
    }
    hops
}

/// What a routing table's text says of the default route's paths, as
/// entries of the list above.
pub fn table_next_hops(output: &str) -> Vec<DefaultNextHop> {
    crate::routes::default_route_legs(output)
        .into_iter()
        .map(|(address, interface)| DefaultNextHop { address, interface })
        .collect()
}

/// The first address in a fragment that could be a next hop.
///
/// Excludes the unspecified address — which appears in every one of these
/// outputs as the *destination* — and anything that is not a host address.
fn first_usable_address(text: &str) -> Option<Ipv4Addr> {
    for token in text.split(|c: char| c.is_whitespace() || c == ',' || c == '[' || c == ']') {
        let cleaned = token.trim_matches(|c: char| !c.is_ascii_digit() && c != '.');
        // A prefix like 0.0.0.0/0 is a destination, never a next hop.
        if cleaned.contains('/') {
            continue;
        }
        let Ok(ip) = cleaned.parse::<Ipv4Addr>() else {
            continue;
        };
        if ip.is_unspecified() || ip.is_broadcast() || ip.is_multicast() || ip.is_loopback() {
            continue;
        }
        return Some(ip);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hop(address: &str, interface: Option<&str>) -> DefaultNextHop {
        DefaultNextHop {
            address: address.into(),
            interface: interface.map(str::to_string),
        }
    }

    /// A FortiGate with two providers at equal cost, in the layout FortiOS
    /// 7.6 printed both replies in; the addresses are invented.
    #[test]
    fn an_equal_cost_default_route_gives_every_next_hop_its_own_interface() {
        let entry = "\
Routing table for VRF=0
Routing entry for 0.0.0.0/0
  Known via \"static\", distance 1, metric 0, best
  * vrf 0 203.0.113.1, via wan1, origin 2
  * vrf 0 198.51.100.1, via wan2, origin 2
";
        assert_eq!(
            parse_default_routes(entry),
            [
                hop("203.0.113.1", Some("wan1")),
                hop("198.51.100.1", Some("wan2"))
            ]
        );
        assert_eq!(
            parse_default_route(entry).map(|h| h.to_string()).as_deref(),
            Some("203.0.113.1"),
            "the one next hop a device is known by is the first"
        );

        let table = "\
Routing table for VRF=0
S*      0.0.0.0/0 [1/0] via 203.0.113.1, wan1, [1/0]
                  [1/0] via 198.51.100.1, wan2, [1/0]
C       192.0.2.0/24 is directly connected, internal
S       172.16.1.0/24 [10/0] via 192.0.2.22, internal, [1/0]
                      [10/0] via 192.0.2.23, internal, [1/0]
";
        assert_eq!(
            parse_default_routes(table),
            [
                hop("203.0.113.1", Some("wan1")),
                hop("198.51.100.1", Some("wan2"))
            ],
            "the second path of another route is not one of the default's"
        );

        // An entry for another prefix has no path of the default route.
        let other = "\
Routing entry for 192.0.2.0/24
  Known via \"static\", distance 10, metric 0, best
  * vrf 0 192.0.2.22, via internal, origin 2
";
        assert!(entry_legs(other).is_empty());

        // One next hop is a list of one, and no default route is none.
        assert_eq!(
            parse_default_routes("S*    0.0.0.0/0 [1/0] via 192.0.2.1\n"),
            [hop("192.0.2.1", None)]
        );
        assert!(parse_default_routes("Default gateway is not set\n").is_empty());

        // What the kept rows add: a next hop no reply's text listed, with
        // the route's interface only where the route has that one hop.
        let rows = crate::routes::parse_routes(table);
        assert_eq!(
            all_next_hops(Some("203.0.113.1"), Vec::new(), Vec::new(), &rows),
            [hop("203.0.113.1", None), hop("198.51.100.1", None)]
        );
        assert_eq!(
            all_next_hops(
                Some("203.0.113.1"),
                Vec::new(),
                table_next_hops(table),
                &rows
            ),
            [
                hop("203.0.113.1", Some("wan1")),
                hop("198.51.100.1", Some("wan2"))
            ]
        );
    }

    /// A switch that does not route has no routing table to print: `show
    /// ip route 0.0.0.0` on a WS-C2960CX without `ip routing` answers with
    /// its default gateway and its redirect cache.
    #[test]
    fn a_switch_that_does_not_route_names_its_default_gateway() {
        let real = "\
Default gateway is 192.0.2.1

Host               Gateway           Last Use    Total Uses  Interface
ICMP redirect cache is empty
";
        assert_eq!(parse_default_route(real), Some(Ipv4Addr::new(192, 0, 2, 1)));
        // One with no gateway set says so, and has none.
        assert_eq!(
            parse_default_route("Default gateway is not set\n\nHost               Gateway           Last Use    Total Uses  Interface\nICMP redirect cache is empty\n"),
            None
        );
    }

    /// The two other ways a switch states it, from ntc-templates' captures.
    /// The addresses under it are the switch's own and are not its gateway,
    /// and a switch with none set has none.
    #[test]
    fn a_switch_s_own_gateway_setting_is_read_wherever_it_is_stated() {
        let procurve = include_str!(
            "../../../resources/templates/tests/hp_procurve/show_ip/hp_procurve_show_ip1.raw"
        );
        assert_eq!(
            stated_gateway(procurve),
            Some(Ipv4Addr::new(10, 11, 11, 254))
        );
        let unset = include_str!(
            "../../../resources/templates/tests/hp_procurve/show_ip/hp_procurve_show_ip.raw"
        );
        assert_eq!(stated_gateway(unset), None);
        // One that routes sends by its table and leaves the setting aside.
        let routes = procurve.replace("IP Routing : Disabled", "IP Routing : Enabled");
        assert_ne!(routes, procurve);
        assert_eq!(stated_gateway(&routes), None);
        let first = include_str!("../../../resources/templates/tests/cisco_s300/show_ip_interface/cisco_s300_show_ip_interface_1.raw");
        assert_eq!(stated_gateway(first), Some(Ipv4Addr::new(10, 255, 1, 51)));
        let last = include_str!("../../../resources/templates/tests/cisco_s300/show_ip_interface/cisco_s300_show_ip_interface_2.raw");
        assert_eq!(stated_gateway(last), Some(Ipv4Addr::new(10, 0, 55, 1)));
        // Its own address is no gateway where no gateway is listed.
        let none = last.split("  Gateway IP Address").next().unwrap();
        assert_eq!(stated_gateway(none), None);
        assert_eq!(
            parse_default_routes(first)
                .iter()
                .map(|h| h.address.as_str())
                .collect::<Vec<_>>(),
            ["10.255.1.51"]
        );
        // A router's table is not that setting.
        assert_eq!(
            stated_gateway("Gateway of last resort is 192.0.2.1 to network 0.0.0.0\nS*    0.0.0.0/0 [1/0] via 192.0.2.1\n"),
            None
        );
    }

    /// Captured from LAB-CORE-SW1 (WS-C2960CX, IOS 15.2(7)E) on 2026-09-12,
    /// byte for byte as `show ip route 0.0.0.0` printed it.
    #[test]
    fn reads_the_descriptor_block_form() {
        let real = "\
Routing entry for 0.0.0.0/0, supernet
  Known via \"static\", distance 1, metric 0, candidate default path
  Routing Descriptor Blocks:
  * 192.168.77.1
      Route metric is 0, traffic share count is 1
";
        assert_eq!(
            parse_default_route(real),
            Some(Ipv4Addr::new(192, 168, 77, 1))
        );
    }

    /// Also captured from the same switch, same day: the piped form.
    #[test]
    fn reads_the_gateway_of_last_resort_form() {
        let real = "\
Gateway of last resort is 192.168.77.1 to network 0.0.0.0
S*    0.0.0.0/0 [1/0] via 192.168.77.1
";
        assert_eq!(
            parse_default_route(real),
            Some(Ipv4Addr::new(192, 168, 77, 1))
        );
    }

    /// The failure that would point every arrow at nothing: `0.0.0.0` is on
    /// every one of these lines as the destination.
    #[test]
    fn never_reports_the_destination_as_the_next_hop() {
        for text in [
            "Gateway of last resort is 192.168.77.1 to network 0.0.0.0",
            "S*    0.0.0.0/0 [1/0] via 192.168.77.1",
            "Routing entry for 0.0.0.0/0, supernet",
        ] {
            let got = parse_default_route(text);
            assert_ne!(
                got,
                Some(Ipv4Addr::UNSPECIFIED),
                "took the destination from {text:?}"
            );
        }
        // The bare destination line alone yields nothing, rather than 0.0.0.0.
        assert_eq!(
            parse_default_route("Routing entry for 0.0.0.0/0, supernet"),
            None
        );
    }

    /// A device with no way out says so, and must not be given one.
    #[test]
    fn no_default_route_is_no_next_hop() {
        assert_eq!(
            parse_default_route("Gateway of last resort is not set"),
            None
        );
        assert_eq!(parse_default_route(""), None);
        assert_eq!(
            parse_default_route("% Invalid input detected at '^' marker."),
            None
        );
        assert_eq!(
            parse_default_route("Codes: L - local, C - connected, S - static"),
            None
        );
    }

    /// The FortiOS and AOS-CX wording of the same line. Shaped, not captured —
    /// there are no credentials for the FortiGate in this session, so this is
    /// the `via` branch being exercised rather than a claim about FortiOS.
    /// A device with no default route was given one: the next hop of the
    /// first route in its table, whatever that route was for. The crawl
    /// then dialled it as the way out, and the diagram's arrows led to it.
    #[test]
    fn a_route_to_somewhere_else_is_not_the_default_route() {
        // An ASA's whole table, with no default in it.
        let asa = "Gateway of last resort is not set\n\nC        10.0.0.0 255.255.255.0 is directly connected, inside\nS        192.168.50.0 255.255.255.0 [1/0] via 10.0.0.9, inside\n";
        assert_eq!(parse_default_route(asa), None);
        // What `| include 0.0.0.0` lets through: the pattern's dots match any character.
        assert_eq!(
            parse_default_route("S     10.0.0.0/8 [1/0] via 192.168.77.254\n"),
            None
        );
        // The default route, in the spellings that put the prefix on the line.
        assert_eq!(
            parse_default_route("S*       0.0.0.0 0.0.0.0 [1/0] via 203.0.113.1, outside\n"),
            Some(Ipv4Addr::new(203, 0, 113, 1))
        );
        assert_eq!(parse_default_route("C  10.0.0.0/24 is directly connected\nS  192.168.50.0/24 [1/0] via 10.0.0.9\nS* 0.0.0.0/0 [1/0] via 10.0.0.1\n"), Some(Ipv4Addr::new(10, 0, 0, 1)));
        assert_eq!(
            parse_default_route(
                "192.0.2.0/24 dev eth0 scope link\ndefault via 192.0.2.1 dev eth0\n"
            ),
            Some(Ipv4Addr::new(192, 0, 2, 1))
        );
    }

    #[test]
    fn reads_a_via_line_with_an_interface_after_it() {
        let text = "S*      0.0.0.0/0 [10/0] via 192.168.77.1, wan1\n";
        assert_eq!(
            parse_default_route(text),
            Some(Ipv4Addr::new(192, 168, 77, 1))
        );
    }

    /// Loopback and multicast are not somewhere traffic leaves by.
    #[test]
    fn ignores_addresses_that_cannot_be_a_next_hop() {
        assert_eq!(
            parse_default_route("S*  0.0.0.0/0 [1/0] via 127.0.0.1"),
            None
        );
        assert_eq!(
            parse_default_route("S*  0.0.0.0/0 [1/0] via 224.0.0.5"),
            None
        );
    }

    #[test]
    fn asks_each_platform_in_its_own_words() {
        assert!(commands_for("WS-C2960CX").contains(&"show ip route 0.0.0.0"));
        assert!(commands_for("FortiGate 60F")
            .iter()
            .any(|c| c.contains("get router info")));
        assert!(commands_for("Junos ex4300").contains(&"show route 0.0.0.0/0"));
        assert!(commands_for("Aruba AOS-CX").contains(&"show ip route 0.0.0.0/0"));
    }
}
