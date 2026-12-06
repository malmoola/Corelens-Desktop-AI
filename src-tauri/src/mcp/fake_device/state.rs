//! The fake device's operational answers, worked out from its running
//! configuration as it stands when the command is typed: a port with
//! `shutdown` (Cisco) or `disable` (Junos) is down, and a static route is
//! installed only where its exit interface is up or its next hop is on a
//! connected subnet of an interface that is up. Recursive next hops,
//! routing protocols and VRFs are not modelled; the one link partner is a
//! router heard over CDP and LLDP on the first trunk port while that port
//! is up.
//!
//! The layouts follow Cisco's and Juniper's command references for
//! `show ip interface brief`, `show interfaces status`,
//! `show interfaces description`, `show cdp neighbors detail`,
//! `show lldp neighbors detail`, `show ip route static`,
//! `show interfaces terse` (as text and as XML) and `show route`, and
//! Arista's for `show interfaces description | json`; none has
//! been captured from a device.

use std::net::Ipv4Addr;

use crate::mcp::changes::diff;

/// One `interface` block of a Cisco-style running configuration.
struct CiscoInterface {
    name: String,
    description: Option<String>,
    shutdown: bool,
    address: Option<(Ipv4Addr, u8)>,
    trunk: bool,
    access_vlan: Option<String>,
}

fn prefix_len(mask: Ipv4Addr) -> Option<u8> {
    let bits = u32::from(mask);
    (bits.leading_ones() == bits.count_ones()).then_some(bits.count_ones() as u8)
}

fn network(address: Ipv4Addr, len: u8) -> Ipv4Addr {
    let mask = if len == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(len))
    };
    Ipv4Addr::from(u32::from(address) & mask)
}

fn contains(net: (Ipv4Addr, u8), address: Ipv4Addr) -> bool {
    network(net.0, net.1) == network(address, net.1)
}

fn cisco_interfaces(running: &[String]) -> Vec<CiscoInterface> {
    let mut out: Vec<CiscoInterface> = Vec::new();
    let mut open = false;
    for line in running {
        if !line.starts_with(' ') {
            open = false;
            if let Some(name) = line.strip_prefix("interface ") {
                out.push(CiscoInterface {
                    name: name.trim().to_string(),
                    description: None,
                    shutdown: false,
                    address: None,
                    trunk: false,
                    access_vlan: None,
                });
                open = true;
            }
            continue;
        }
        let Some(i) = out.last_mut().filter(|_| open) else {
            continue;
        };
        let l = line.trim();
        let lower = l.to_ascii_lowercase();
        let words: Vec<&str> = l.split_whitespace().collect();
        if lower == "shutdown" {
            i.shutdown = true;
        } else if lower == "no shutdown" {
            i.shutdown = false;
        } else if let Some(d) = l.strip_prefix("description ") {
            i.description = Some(d.trim().to_string());
        } else if lower.starts_with("ip address ")
            && !lower.ends_with(" secondary")
            && words.len() >= 4
        {
            if let (Ok(a), Ok(m)) = (words[2].parse::<Ipv4Addr>(), words[3].parse::<Ipv4Addr>()) {
                i.address = prefix_len(m).map(|len| (a, len));
            }
        } else if lower.starts_with("ip address ") && words.len() == 3 {
            // NX-OS and EOS: the address with its prefix length.
            if let Some((a, len)) = words[2].split_once('/') {
                if let (Ok(a), Ok(len)) = (a.parse::<Ipv4Addr>(), len.parse::<u8>()) {
                    i.address = (len <= 32).then_some((a, len));
                }
            }
        } else if lower == "switchport mode trunk" {
            i.trunk = true;
        } else if let Some(v) = lower.strip_prefix("switchport access vlan ") {
            i.access_vlan = Some(v.trim().to_string());
        }
    }
    out
}

/// The short name `show interfaces status` prints, and whether the
/// interface is a port it lists at all (an SVI, a loopback or a tunnel is
/// not).
fn short_port(name: &str) -> Option<(String, &'static str, &'static str)> {
    // (long prefix, short prefix, speed when connected, media type)
    const PORTS: &[(&str, &str, &str, &str)] = &[
        ("TwentyFiveGigE", "Twe", "25G", "SFP-25GBase-SR"),
        ("TenGigabitEthernet", "Te", "10G", "SFP-10GBase-SR"),
        ("FortyGigabitEthernet", "Fo", "40G", "QSFP-40G-SR4"),
        ("HundredGigE", "Hu", "100G", "QSFP-100G-SR4"),
        ("GigabitEthernet", "Gi", "1000", "10/100/1000BaseTX"),
        ("FastEthernet", "Fa", "100", "10/100BaseTX"),
        ("Port-channel", "Po", "1000", ""),
        ("Ethernet", "Eth", "1000", "10Gbase-SR"),
    ];
    let lower = name.to_ascii_lowercase();
    PORTS
        .iter()
        .find(|(long, ..)| lower.starts_with(&long.to_ascii_lowercase()))
        .map(|(long, short, speed, media)| {
            (format!("{short}{}", &name[long.len()..]), *speed, *media)
        })
}

/// Cisco `show ip interface brief`: every interface, its address, and
/// `administratively down` where it is shut.
pub fn cisco_ip_interface_brief(running: &[String]) -> String {
    let mut out = String::from(
        "Interface              IP-Address      OK? Method Status                Protocol\r\n",
    );
    for i in cisco_interfaces(running) {
        let (ip, method) = match i.address {
            Some((a, _)) => (a.to_string(), "manual"),
            None => ("unassigned".to_string(), "unset"),
        };
        let (status, protocol) = if i.shutdown {
            ("administratively down", "down")
        } else {
            ("up", "up")
        };
        out.push_str(&format!(
            "{:<23}{:<16}YES {:<7}{:<22}{}\r\n",
            i.name, ip, method, status, protocol
        ));
    }
    out
}

/// Cisco `show interfaces status`: each switch port, `disabled` where it
/// is shut and `connected` otherwise.
pub fn cisco_interfaces_status(running: &[String]) -> String {
    let mut out =
        String::from("Port      Name               Status       Vlan       Duplex  Speed Type\r\n");
    for i in cisco_interfaces(running) {
        let Some((port, speed, media)) = short_port(&i.name) else {
            continue;
        };
        let name: String = i
            .description
            .as_deref()
            .unwrap_or("")
            .chars()
            .take(18)
            .collect();
        let vlan = if i.trunk {
            "trunk".to_string()
        } else {
            i.access_vlan.clone().unwrap_or_else(|| "1".into())
        };
        let (status, duplex, speed) = if i.shutdown {
            ("disabled", "auto", "auto")
        } else {
            ("connected", "full", speed)
        };
        out.push_str(
            &format!(
                "{port:<10}{name:<19}{status:<13}{vlan:<11}{duplex:>6} {speed:>6} {media}\r\n"
            )
            .replace(" \r\n", "\r\n"),
        );
    }
    out
}

/// Cisco `show interfaces description`: every interface by its short name,
/// `admin down` where it is shut, and its description.
pub fn cisco_interfaces_description(running: &[String]) -> String {
    let mut out =
        String::from("Interface                      Status         Protocol Description\r\n");
    for i in cisco_interfaces(running) {
        let name = short_port(&i.name)
            .map(|(p, ..)| p)
            .unwrap_or_else(|| i.name.replace("Vlan", "Vl"));
        let (status, protocol) = if i.shutdown {
            ("admin down", "down")
        } else {
            ("up", "up")
        };
        let line = format!(
            "{name:<31}{status:<15}{protocol:<9}{}",
            i.description.as_deref().unwrap_or("")
        );
        out.push_str(&format!("{}\r\n", line.trim_end()));
    }
    out
}

/// The one neighbour the fake has: a router on the first port that is a
/// trunk, heard over CDP and LLDP while that port is not shut.
fn cisco_neighbour_port(running: &[String]) -> Option<String> {
    cisco_interfaces(running)
        .into_iter()
        .find(|i| i.trunk && !i.shutdown)
        .map(|i| i.name)
}

/// Cisco `show cdp neighbors detail`: the router on the uplink, while it is up.
pub fn cisco_cdp_neighbors_detail(running: &[String]) -> String {
    let Some(port) = cisco_neighbour_port(running) else {
        return String::new();
    };
    format!(
        "-------------------------\r\nDevice ID: RTR1\r\nEntry address(es): \r\n  IP address: 192.0.2.1\r\nPlatform: cisco ISR4331,  Capabilities: Router Switch IGMP \r\nInterface: {port},  Port ID (outgoing port): GigabitEthernet0/0/1\r\nHoldtime : 164 sec\r\n\r\nVersion :\r\nCisco IOS Software [Cupertino], ISR Software (X86_64_LINUX_IOSD-UNIVERSALK9-M), Version 17.9.4a, RELEASE SOFTWARE (fc3)\r\n\r\nadvertisement version: 2\r\nDuplex: full\r\nManagement address(es): \r\n  IP address: 192.0.2.1\r\n\r\n"
    )
}

/// Cisco `show lldp neighbors detail`: the router on the uplink, while it is up.
pub fn cisco_lldp_neighbors_detail(running: &[String]) -> String {
    let Some(port) = cisco_neighbour_port(running) else {
        return "\r\nTotal entries displayed: 0\r\n".into();
    };
    let short = short_port(&port).map(|(p, ..)| p).unwrap_or(port);
    format!(
        "------------------------------------------------\r\nLocal Intf: {short}\r\nChassis id: 0200.0c99.0001\r\nPort id: Gi0/0/1\r\nPort Description: TO-SW1\r\nSystem Name: RTR1\r\n\r\nSystem Description: \r\nCisco IOS Software [Cupertino], ISR Software (X86_64_LINUX_IOSD-UNIVERSALK9-M), Version 17.9.4a, RELEASE SOFTWARE (fc3)\r\n\r\nTime remaining: 101 seconds\r\nSystem Capabilities: B,R\r\nEnabled Capabilities: R\r\nManagement Addresses:\r\n    IP: 192.0.2.1\r\nAuto Negotiation - not supported\r\nPhysical media capabilities - not advertised\r\nMedia Attachment Unit type - not advertised\r\nVlan ID: - not advertised\r\n\r\n\r\nTotal entries displayed: 1\r\n"
    )
}

/// A static route as configured: where it goes and how.
struct StaticRoute {
    net: (Ipv4Addr, u8),
    next_hop: Option<Ipv4Addr>,
    exit: Option<String>,
    distance: u32,
}

/// An interface name in the spelling the device keeps.
fn full_name(typed: &str) -> String {
    let line = diff::canonical(&format!("interface {typed}"));
    line.strip_prefix("interface ").unwrap_or(typed).to_string()
}

fn cisco_static_routes(running: &[String]) -> Vec<StaticRoute> {
    let mut out = Vec::new();
    for line in running.iter().filter(|l| !l.starts_with(' ')) {
        let words: Vec<&str> = line.split_whitespace().collect();
        // `ip route vrf …` is not in the global table.
        if words.len() < 5 || words[0] != "ip" || words[1] != "route" || words[2] == "vrf" {
            continue;
        }
        let (Ok(net), Ok(mask)) = (words[2].parse::<Ipv4Addr>(), words[3].parse::<Ipv4Addr>())
        else {
            continue;
        };
        let Some(len) = prefix_len(mask) else {
            continue;
        };
        let mut rest = words[4..].iter().peekable();
        let mut next_hop = None;
        let mut exit = None;
        if let Some(first) = rest.next() {
            match first.parse::<Ipv4Addr>() {
                Ok(a) => next_hop = Some(a),
                Err(_) => {
                    // Kept under the interface's full name, as the device
                    // keeps it (`Gi1/0/24` → `GigabitEthernet1/0/24`).
                    exit = Some(full_name(first));
                    if let Some(a) = rest.peek().and_then(|w| w.parse::<Ipv4Addr>().ok()) {
                        next_hop = Some(a);
                        rest.next();
                    }
                }
            }
        }
        let distance = rest.next().and_then(|w| w.parse().ok()).unwrap_or(1);
        out.push(StaticRoute {
            net: (network(net, len), len),
            next_hop,
            exit,
            distance,
        });
    }
    out
}

/// Cisco `show ip route static`: for each prefix, the `ip route` lines
/// with the lowest distance among those that can be reached, where a line
/// can be reached when its exit interface is up (`Null0` always is) or its
/// next hop is on a connected subnet that is up. Lines at the same distance
/// are one entry with a path each.
pub fn cisco_ip_route_static(running: &[String]) -> String {
    let interfaces = cisco_interfaces(running);
    let up_subnets: Vec<(Ipv4Addr, u8)> = interfaces
        .iter()
        .filter(|i| !i.shutdown)
        .filter_map(|i| i.address)
        .collect();
    let reachable: Vec<StaticRoute> = cisco_static_routes(running)
        .into_iter()
        .filter(|r| match (&r.exit, r.next_hop) {
            (Some(exit), _) => {
                exit.eq_ignore_ascii_case("null0")
                    || interfaces
                        .iter()
                        .any(|i| i.name.eq_ignore_ascii_case(exit) && !i.shutdown)
            }
            (None, Some(nh)) => up_subnets.iter().any(|net| contains(*net, nh)),
            (None, None) => false,
        })
        .collect();
    let mut installed: Vec<&StaticRoute> = reachable
        .iter()
        .filter(|r| {
            reachable
                .iter()
                .filter(|o| o.net == r.net)
                .all(|o| o.distance >= r.distance)
        })
        .collect();
    // Prefixes in address order; a prefix's paths in the order typed.
    installed.sort_by_key(|r| (u32::from(r.net.0), r.net.1));
    let default = installed.iter().find(|r| r.net.1 == 0);
    let mut out = String::from(
        "Codes: L - local, C - connected, S - static, R - RIP, M - mobile, B - BGP\r\n       D - EIGRP, EX - EIGRP external, O - OSPF, IA - OSPF inter area\r\n       * - candidate default, U - per-user static route\r\n\r\n",
    );
    match default {
        Some(r) => out.push_str(&format!(
            "Gateway of last resort is {} to network 0.0.0.0\r\n\r\n",
            r.next_hop
                .map(|a| a.to_string())
                .or_else(|| r.exit.clone())
                .unwrap_or_default()
        )),
        None => out.push_str("Gateway of last resort is not set\r\n\r\n"),
    }
    let mut previous: Option<(Ipv4Addr, u8)> = None;
    let mut indent = 0;
    for r in &installed {
        let via = match (&r.exit, r.next_hop) {
            (Some(exit), Some(nh)) => format!("[{}/0] via {nh}, {exit}", r.distance),
            (None, Some(nh)) => format!("[{}/0] via {nh}", r.distance),
            (Some(exit), None) => format!("is directly connected, {exit}"),
            (None, None) => continue,
        };
        if previous == Some(r.net) {
            // Another path to the prefix above, under its first.
            out.push_str(&format!("{:indent$}{via}\r\n", ""));
            continue;
        }
        let code = if r.net.1 == 0 { "S*" } else { "S " };
        let head = format!("{code}       {}/{} ", r.net.0, r.net.1);
        indent = head.len();
        out.push_str(&format!("{head}{via}\r\n"));
        previous = Some(r.net);
    }
    out
}

/// One interface of a Junos configuration and its logical units.
#[derive(Default)]
struct JunosInterface {
    name: String,
    disabled: bool,
    units: Vec<JunosUnit>,
}

/// One logical unit: its number, `disable`, its family as `show interfaces
/// terse` names it, and its address.
#[derive(Default)]
struct JunosUnit {
    unit: String,
    disabled: bool,
    family: Option<String>,
    address: Option<(Ipv4Addr, u8)>,
}

fn junos_interfaces(running: &[String]) -> Vec<JunosInterface> {
    let mut out: Vec<JunosInterface> = Vec::new();
    for line in running {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() < 3 || words[0] != "set" || words[1] != "interfaces" {
            continue;
        }
        let name = words[2];
        let at = match out.iter().position(|i| i.name == name) {
            Some(at) => at,
            None => {
                out.push(JunosInterface {
                    name: name.to_string(),
                    ..Default::default()
                });
                out.len() - 1
            }
        };
        let i = &mut out[at];
        match &words[3..] {
            ["disable"] => i.disabled = true,
            ["unit", unit, rest @ ..] => {
                let u = match i.units.iter().position(|u| u.unit == *unit) {
                    Some(u) => u,
                    None => {
                        i.units.push(JunosUnit {
                            unit: unit.to_string(),
                            ..Default::default()
                        });
                        i.units.len() - 1
                    }
                };
                let u = &mut i.units[u];
                match rest {
                    ["disable"] => u.disabled = true,
                    ["family", family, more @ ..] => {
                        u.family = Some(if *family == "ethernet-switching" {
                            "eth-switch".into()
                        } else {
                            family.to_string()
                        });
                        if let ["address", address, ..] = more {
                            if let Some((a, len)) = address.split_once('/') {
                                if let (Ok(a), Ok(len)) = (a.parse::<Ipv4Addr>(), len.parse::<u8>())
                                {
                                    u.address = Some((a, len));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out
}

/// Junos `show interfaces terse`: `down` where an interface or a unit has
/// `disable`, and a unit's link down under a disabled interface.
pub fn junos_interfaces_terse(running: &[String]) -> String {
    let row = |name: &str, admin: bool, link: bool, proto: &str, local: &str| -> String {
        let r = format!(
            "{name:<24}{:<6}{:<5}{proto:<9}{local}",
            if admin { "up" } else { "down" },
            if link { "up" } else { "down" }
        );
        format!("{}\r\n", r.trim_end())
    };
    let mut out = String::from(
        "Interface               Admin Link Proto    Local                 Remote\r\n",
    );
    for i in junos_interfaces(running) {
        out.push_str(&row(&i.name, !i.disabled, !i.disabled, "", ""));
        for u in &i.units {
            let local = u
                .address
                .map(|(a, len)| format!("{a}/{len}"))
                .unwrap_or_default();
            out.push_str(&row(
                &format!("{}.{}", i.name, u.unit),
                !u.disabled,
                !i.disabled && !u.disabled,
                u.family.as_deref().unwrap_or(""),
                &local,
            ));
        }
    }
    out
}

/// Junos `show interfaces terse | display xml`: each interface and unit
/// with its admin and operational state, and a unit's address.
pub fn junos_interfaces_terse_xml(running: &[String]) -> String {
    let status = |up: bool| if up { "up" } else { "down" };
    let mut out = String::from("<rpc-reply xmlns:junos=\"http://xml.juniper.net/junos/23.4R1/junos\">\r\n<interface-information xmlns=\"http://xml.juniper.net/junos/23.4R1/junos-interface\" junos:style=\"terse\">\r\n");
    for i in junos_interfaces(running) {
        out.push_str(&format!("<physical-interface>\r\n<name>{}</name>\r\n<admin-status>{}</admin-status>\r\n<oper-status>{}</oper-status>\r\n", i.name, status(!i.disabled), status(!i.disabled)));
        for u in &i.units {
            out.push_str(&format!("<logical-interface>\r\n<name>{}.{}</name>\r\n<admin-status>{}</admin-status>\r\n<oper-status>{}</oper-status>\r\n", i.name, u.unit, status(!u.disabled), status(!i.disabled && !u.disabled)));
            if let Some((a, len)) = u.address {
                out.push_str(&format!("<address-family>\r\n<address-family-name>{}</address-family-name>\r\n<interface-address>\r\n<ifa-local>{a}/{len}</ifa-local>\r\n</interface-address>\r\n</address-family>\r\n", u.family.as_deref().unwrap_or("inet")));
            }
            out.push_str("</logical-interface>\r\n");
        }
        out.push_str("</physical-interface>\r\n");
    }
    out.push_str("</interface-information>\r\n</rpc-reply>\r\n");
    out
}

/// A Junos `| display xml` reply holding no entries of `container`.
pub fn junos_empty_xml(container: &str) -> String {
    format!("<rpc-reply xmlns:junos=\"http://xml.juniper.net/junos/23.4R1/junos\">\r\n<{container}>\r\n</{container}>\r\n</rpc-reply>\r\n")
}

/// One route of `show route`: its destination, protocol, preference and
/// the lines under it.
type JunosRoute = ((Ipv4Addr, u8), &'static str, u32, Vec<String>);

/// Junos `show route`: direct and local routes of the units that are up,
/// and the static routes with a next hop on one of them; a static route
/// none of whose next hops is counted as hidden. Each destination has one
/// active route, the one with the lowest preference, listed first.
pub fn junos_show_route(running: &[String]) -> String {
    let mut connected: Vec<((Ipv4Addr, u8), String)> = Vec::new();
    for i in junos_interfaces(running) {
        for u in &i.units {
            if let Some(a) = u.address.filter(|_| !i.disabled && !u.disabled) {
                connected.push((a, format!("{}.{}", i.name, u.unit)));
            }
        }
    }
    let mut routes: Vec<JunosRoute> = Vec::new();
    for ((a, len), via) in &connected {
        routes.push((
            (network(*a, *len), *len),
            "Direct",
            0,
            vec![format!("via {via}")],
        ));
        routes.push(((*a, 32), "Local", 0, vec![format!("Local via {via}")]));
    }
    // One static route per destination, with each of its next hops.
    let mut statics: Vec<((Ipv4Addr, u8), Vec<Ipv4Addr>)> = Vec::new();
    for line in running {
        let words: Vec<&str> = line.split_whitespace().collect();
        let ["set", "routing-options", "static", "route", dest, "next-hop", nh] = words[..] else {
            continue;
        };
        let (Some((a, len)), Ok(nh)) = (dest.split_once('/'), nh.parse::<Ipv4Addr>()) else {
            continue;
        };
        let (Ok(a), Ok(len)) = (a.parse::<Ipv4Addr>(), len.parse::<u8>()) else {
            continue;
        };
        let net = (network(a, len), len);
        match statics.iter_mut().find(|(n, _)| *n == net) {
            Some((_, hops)) => hops.push(nh),
            None => statics.push((net, vec![nh])),
        }
    }
    let mut hidden: Vec<(Ipv4Addr, u8)> = Vec::new();
    for (net, hops) in statics {
        let under: Vec<String> = hops
            .iter()
            .filter_map(|nh| {
                connected
                    .iter()
                    .find(|(c, _)| contains(*c, *nh))
                    .map(|(_, via)| format!("to {nh} via {via}"))
            })
            .collect();
        if under.is_empty() {
            hidden.push(net);
        } else {
            routes.push((net, "Static", 5, under));
        }
    }
    routes.sort_by_key(|(net, _, preference, _)| (u32::from(net.0), net.1, *preference));
    let mut destinations: Vec<(Ipv4Addr, u8)> = routes
        .iter()
        .map(|(net, ..)| *net)
        .chain(hidden.iter().copied())
        .collect();
    destinations.sort_by_key(|net| (u32::from(net.0), net.1));
    destinations.dedup();
    let active = {
        let mut seen: Vec<(Ipv4Addr, u8)> = routes.iter().map(|(net, ..)| *net).collect();
        seen.dedup();
        seen.len()
    };
    let mut out = format!(
        "\r\ninet.0: {} destinations, {} routes ({active} active, 0 holddown, {} hidden)\r\n+ = Active Route, - = Last Active, * = Both\r\n\r\n",
        destinations.len(),
        routes.len() + hidden.len(),
        hidden.len()
    );
    let mut previous: Option<(Ipv4Addr, u8)> = None;
    for ((a, len), protocol, preference, under) in routes {
        let first = previous != Some((a, len));
        let head = if first {
            format!("{:<19}*", format!("{a}/{len}"))
        } else {
            " ".repeat(20)
        };
        out.push_str(&format!(
            "{head}[{protocol}/{preference}] 1w0d 00:00:00\r\n"
        ));
        for (n, line) in under.iter().enumerate() {
            // The next hop in use is marked; a local route has none.
            let marker = if n == 0 && protocol != "Local" {
                ">"
            } else {
                " "
            };
            out.push_str(&format!("                    {marker}  {line}\r\n"));
        }
        previous = Some((a, len));
    }
    out
}

/// Arista EOS `show interfaces description | json`: every interface keyed
/// by its name, `adminDown` where it is shut, and its description, as the
/// EOS command reference gives the structured form.
pub fn eos_interfaces_description_json(running: &[String]) -> String {
    let mut descriptions = serde_json::Map::new();
    for i in cisco_interfaces(running) {
        let (status, protocol) = if i.shutdown {
            ("adminDown", "down")
        } else {
            ("up", "up")
        };
        descriptions.insert(i.name.clone(), serde_json::json!({ "description": i.description.unwrap_or_default(), "interfaceStatus": status, "lineProtocolStatus": protocol }));
    }
    format!(
        "{}\r\n",
        serde_json::json!({ "interfaceDescriptions": descriptions })
    )
}

/// Arista EOS `show interfaces status | json`: each interface keyed by its
/// name, `disabled` where it is shut, as the EOS command reference gives
/// the structured form.
pub fn eos_interfaces_status_json(running: &[String]) -> String {
    let mut statuses = serde_json::Map::new();
    for i in cisco_interfaces(running) {
        let link = if i.shutdown { "disabled" } else { "connected" };
        statuses.insert(i.name.clone(), serde_json::json!({ "description": i.description.unwrap_or_default(), "linkStatus": link, "lineProtocolStatus": if i.shutdown { "down" } else { "up" }, "duplex": "duplexFull", "bandwidth": 1_000_000_000u64 }));
    }
    format!(
        "{}\r\n",
        serde_json::json!({ "interfaceStatuses": statuses })
    )
}

/// Arista EOS `show ip interface brief | json`: the interfaces with an
/// address, keyed by name.
pub fn eos_ip_interface_brief_json(running: &[String]) -> String {
    let mut interfaces = serde_json::Map::new();
    for i in cisco_interfaces(running) {
        let Some((address, len)) = i.address else {
            continue;
        };
        let status = if i.shutdown { "disabled" } else { "connected" };
        interfaces.insert(i.name.clone(), serde_json::json!({ "name": i.name, "interfaceStatus": status, "lineProtocolStatus": if i.shutdown { "down" } else { "up" }, "interfaceAddress": { "ipAddr": { "address": address.to_string(), "maskLen": len } } }));
    }
    format!("{}\r\n", serde_json::json!({ "interfaces": interfaces }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_string).collect()
    }

    const IOS: &str = "hostname SW1\ninterface GigabitEthernet1/0/1\n description uplink to RTR1\n switchport mode trunk\ninterface GigabitEthernet1/0/24\n description spare\n shutdown\ninterface Vlan10\n ip address 192.0.2.10 255.255.255.0\nip default-gateway 192.0.2.1";

    #[test]
    fn the_status_of_the_unchanged_switch_is_what_it_always_answered() {
        assert_eq!(
            cisco_interfaces_status(&lines(IOS)),
            "Port      Name               Status       Vlan       Duplex  Speed Type\r\nGi1/0/1   uplink to RTR1     connected    trunk        full   1000 10/100/1000BaseTX\r\nGi1/0/24  spare              disabled     1            auto   auto 10/100/1000BaseTX\r\n"
        );
    }

    #[test]
    fn a_port_with_shutdown_is_administratively_down() {
        let brief = cisco_ip_interface_brief(&lines(IOS));
        assert!(
            brief.contains(
                "GigabitEthernet1/0/1   unassigned      YES unset  up                    up\r\n"
            ),
            "{brief}"
        );
        assert!(
            brief.contains(
                "GigabitEthernet1/0/24  unassigned      YES unset  administratively down down\r\n"
            ),
            "{brief}"
        );
        assert!(
            brief.contains(
                "Vlan10                 192.0.2.10      YES manual up                    up\r\n"
            ),
            "{brief}"
        );
        let shut = lines(&IOS.replace(
            " switchport mode trunk",
            " switchport mode trunk\n shutdown",
        ));
        assert!(cisco_ip_interface_brief(&shut).contains(
            "GigabitEthernet1/0/1   unassigned      YES unset  administratively down down"
        ));
        assert!(cisco_interfaces_status(&shut)
            .contains("Gi1/0/1   uplink to RTR1     disabled     trunk"));
        let back = lines(&IOS.replace(" shutdown", " no shutdown"));
        assert!(
            cisco_interfaces_status(&back).contains("Gi1/0/24  spare              connected    1")
        );
    }

    #[test]
    fn static_routes_are_installed_only_where_they_can_be_reached() {
        let running = lines(&format!("{IOS}\nip route 0.0.0.0 0.0.0.0 192.0.2.1\nip route 198.51.100.0 255.255.255.0 192.0.2.254 20\nip route 203.0.113.0 255.255.255.0 GigabitEthernet1/0/24\nip route 10.99.0.0 255.255.0.0 10.0.0.1\nip route vrf MGMT 10.1.0.0 255.255.0.0 192.0.2.1"));
        let table = cisco_ip_route_static(&running);
        assert!(
            table.contains("Gateway of last resort is 192.0.2.1 to network 0.0.0.0"),
            "{table}"
        );
        assert!(
            table.contains("S*       0.0.0.0/0 [1/0] via 192.0.2.1\r\n"),
            "{table}"
        );
        assert!(
            table.contains("S        198.51.100.0/24 [20/0] via 192.0.2.254\r\n"),
            "{table}"
        );
        // Out of a shut port, and to a next hop on no connected subnet.
        assert!(
            !table.contains("203.0.113.0") && !table.contains("10.99.0.0"),
            "{table}"
        );
        assert!(
            !table.contains("10.1.0.0"),
            "a VRF's route is not in the global table: {table}"
        );
        // The SVI shut takes every route through it away.
        let shut = lines(
            &(IOS.replace(
                " ip address 192.0.2.10 255.255.255.0",
                " ip address 192.0.2.10 255.255.255.0\n shutdown",
            ) + "\nip route 0.0.0.0 0.0.0.0 192.0.2.1"),
        );
        let table = cisco_ip_route_static(&shut);
        assert!(
            table.contains("Gateway of last resort is not set") && !table.contains("S*"),
            "{table}"
        );
    }

    #[test]
    fn an_exit_interface_is_matched_however_it_was_typed() {
        let with = |route: &str| cisco_ip_route_static(&lines(&format!("{IOS}\n{route}")));
        // Gi1/0/24 is shut, typed short or in full.
        let table = with("ip route 203.0.113.0 255.255.255.0 Gi1/0/24");
        assert!(!table.contains("203.0.113.0"), "{table}");
        let table = with("ip route 203.0.113.0 255.255.255.0 gigabitethernet1/0/24");
        assert!(!table.contains("203.0.113.0"), "{table}");
        // Up, and printed under the name the device keeps.
        let table = with("ip route 203.0.113.0 255.255.255.0 Gi1/0/1");
        assert!(
            table.contains(
                "S        203.0.113.0/24 is directly connected, GigabitEthernet1/0/1\r\n"
            ),
            "{table}"
        );
        // An interface the device does not have carries nothing; Null0 always does.
        let table = with("ip route 203.0.113.0 255.255.255.0 GigabitEthernet9/0/9");
        assert!(!table.contains("203.0.113.0"), "{table}");
        let table = with("ip route 203.0.113.0 255.255.255.0 Null0");
        assert!(
            table.contains("S        203.0.113.0/24 is directly connected, Null0\r\n"),
            "{table}"
        );
    }

    #[test]
    fn only_the_lowest_distance_to_a_prefix_is_installed_and_equal_ones_share_it() {
        let with = |routes: &str| cisco_ip_route_static(&lines(&format!("{IOS}\n{routes}")));
        // A floating route stays out while the one it backs up is reachable.
        let table =
            with("ip route 0.0.0.0 0.0.0.0 192.0.2.1\nip route 0.0.0.0 0.0.0.0 192.0.2.254 250");
        assert!(
            table.contains("S*       0.0.0.0/0 [1/0] via 192.0.2.1\r\n"),
            "{table}"
        );
        assert!(
            !table.contains("192.0.2.254") && table.matches("0.0.0.0/0").count() == 1,
            "{table}"
        );
        // And comes in when that one cannot be reached.
        let table =
            with("ip route 0.0.0.0 0.0.0.0 10.0.0.1\nip route 0.0.0.0 0.0.0.0 192.0.2.254 250");
        assert!(
            table.contains("Gateway of last resort is 192.0.2.254 to network 0.0.0.0"),
            "{table}"
        );
        assert!(
            table.contains("S*       0.0.0.0/0 [250/0] via 192.0.2.254\r\n"),
            "{table}"
        );
        // Two at the same distance are one entry with two paths.
        let table = with("ip route 0.0.0.0 0.0.0.0 192.0.2.1\nip route 0.0.0.0 0.0.0.0 192.0.2.2");
        assert!(table.contains("S*       0.0.0.0/0 [1/0] via 192.0.2.1\r\n                   [1/0] via 192.0.2.2\r\n"), "{table}");
        assert_eq!(table.matches("0.0.0.0/0").count(), 1, "{table}");
    }

    const JUNOS: &str = "set system host-name SW1\nset interfaces ge-0/0/1 description uplink\nset interfaces ge-0/0/5 description spare\nset interfaces irb unit 10 family inet address 192.0.2.10/24\nset routing-options static route 0.0.0.0/0 next-hop 192.0.2.1";

    #[test]
    fn a_disabled_junos_interface_is_down() {
        let terse = junos_interfaces_terse(&lines(JUNOS));
        assert!(
            terse.contains("ge-0/0/5                up    up\r\n"),
            "{terse}"
        );
        assert!(
            terse.contains("irb.10                  up    up   inet     192.0.2.10/24\r\n"),
            "{terse}"
        );
        let disabled = lines(&format!(
            "{JUNOS}\nset interfaces ge-0/0/5 disable\nset interfaces irb unit 10 disable"
        ));
        let terse = junos_interfaces_terse(&disabled);
        assert!(
            terse.contains("ge-0/0/5                down  down\r\n"),
            "{terse}"
        );
        assert!(
            terse.contains("irb.10                  down  down inet     192.0.2.10/24\r\n"),
            "{terse}"
        );
    }

    #[test]
    fn junos_routes_follow_the_units_that_are_up() {
        let table = junos_show_route(&lines(JUNOS));
        assert!(
            table.contains("inet.0: 3 destinations, 3 routes (3 active, 0 holddown, 0 hidden)"),
            "{table}"
        );
        assert!(table.contains("0.0.0.0/0          *[Static/5] 1w0d 00:00:00\r\n                    >  to 192.0.2.1 via irb.10\r\n"), "{table}");
        assert!(table.contains("192.0.2.0/24       *[Direct/0]"), "{table}");
        assert!(table.contains("192.0.2.10/32      *[Local/0]"), "{table}");
        let disabled = lines(&format!("{JUNOS}\nset interfaces irb unit 10 disable"));
        let table = junos_show_route(&disabled);
        assert!(
            table.contains("inet.0: 1 destinations, 1 routes (0 active, 0 holddown, 1 hidden)")
                && !table.contains("*["),
            "{table}"
        );
    }

    #[test]
    fn a_junos_destination_with_two_routes_has_one_active() {
        let running = lines(&format!(
            "{JUNOS}\nset routing-options static route 192.0.2.0/24 next-hop 192.0.2.1"
        ));
        let table = junos_show_route(&running);
        assert!(
            table.contains("inet.0: 3 destinations, 4 routes (3 active, 0 holddown, 0 hidden)"),
            "{table}"
        );
        assert!(table.contains("192.0.2.0/24       *[Direct/0] 1w0d 00:00:00\r\n                    >  via irb.10\r\n                    [Static/5] 1w0d 00:00:00\r\n                    >  to 192.0.2.1 via irb.10\r\n"), "{table}");
        assert_eq!(table.matches("*[").count(), 3, "{table}");
        // Two next hops of one static route are one route.
        let running = lines(&format!(
            "{JUNOS}\nset routing-options static route 0.0.0.0/0 next-hop 192.0.2.2"
        ));
        let table = junos_show_route(&running);
        assert!(
            table.contains("inet.0: 3 destinations, 3 routes (3 active, 0 holddown, 0 hidden)"),
            "{table}"
        );
        assert!(table.contains("0.0.0.0/0          *[Static/5] 1w0d 00:00:00\r\n                    >  to 192.0.2.1 via irb.10\r\n                       to 192.0.2.2 via irb.10\r\n"), "{table}");
    }
}
