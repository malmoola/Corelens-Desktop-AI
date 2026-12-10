//! This machine's own IPv4 networks: the subnets its interfaces sit on and
//! the gateway its default route leaves by.
//!
//! A first answer for "where do I start" on a laptop plugged into a port of
//! a network nobody has described yet: the gateway is a good first device to
//! log in to, and the attached subnet a good first sweep. Read from the
//! operating system only. Nothing is sent: the one socket used is a UDP
//! socket that is connected, which makes the system choose a route and a
//! source address, and never written to.
//!
//! How each system is read, numbers rather than text where a system offers
//! them, because a command's text can change with the language it runs in:
//!
//! - **Addresses.** `getifaddrs` on Linux and macOS, `GetAdaptersAddresses`
//!   on Windows.
//! - **The interface the default route leaves by.** On Linux the route
//!   table in `/proc/net/route` names it. Elsewhere it is the interface
//!   holding the address the system picks as the source for a destination
//!   outside every attached subnet.
//! - **The gateway.** `/proc/net/route` on Linux, the adapter's gateway list
//!   on Windows. On macOS it is not read: the routing table there is only
//!   available as `route(8)` text or as routing-socket messages, and neither
//!   has been read on a Mac yet, so the gateway is left empty rather than
//!   guessed.

use std::net::Ipv4Addr;

use crate::sweep::{parse_cidr, MAX_SWEEP_HOSTS};

/// One interface address worth sweeping.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalInterface {
    /// The interface's name as the system shows it (`eth0`, `en0`, `Wi-Fi`).
    pub name: String,
    /// This machine's address on it.
    pub address: String,
    pub prefix: u8,
    /// The subnet, as a sweep takes it: `192.0.2.0/24`.
    pub subnet: String,
    /// How many addresses a sweep of it tries.
    pub hosts: u32,
    /// Whether the default route leaves by this interface.
    pub default_route: bool,
}

/// What this machine says about its own networks.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalNetworks {
    /// The default route's interface first, then the others in the order
    /// the system lists them.
    pub interfaces: Vec<LocalInterface>,
    /// The default route's next hop, where the system says.
    pub gateway: Option<String>,
}

/// One IPv4 address as the system lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawAddress {
    pub name: String,
    pub address: Ipv4Addr,
    pub prefix: u8,
}

/// The default route as read: which interface it leaves by, known by name
/// or by the source address the system picks, and its gateway where known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawDefault {
    pub interface: Option<String>,
    pub source: Option<Ipv4Addr>,
    pub gateway: Option<Ipv4Addr>,
}

/// The networks from what was read.
///
/// Loopback and link-local addresses are left out (nothing to find there),
/// as are a /32 (the address alone, nothing beside it) and anything wider
/// than a sweep may be. Two addresses on one subnet list it once.
pub fn assemble(addresses: Vec<RawAddress>, default: Option<RawDefault>) -> LocalNetworks {
    let default = default.unwrap_or_default();
    let mut interfaces: Vec<LocalInterface> = Vec::new();
    for raw in addresses {
        let a = raw.address;
        if a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_multicast() {
            continue;
        }
        if raw.prefix >= 32 {
            continue;
        }
        let Ok(cidr) = parse_cidr(&format!("{a}/{}", raw.prefix)) else {
            continue;
        };
        if cidr.host_count() > MAX_SWEEP_HOSTS {
            continue;
        }
        let subnet = format!("{}/{}", cidr.network(), cidr.prefix());
        let default_route =
            default.interface.as_deref() == Some(raw.name.as_str()) || default.source == Some(a);
        if let Some(seen) = interfaces.iter_mut().find(|i| i.subnet == subnet) {
            // Listed once, by the interface the default route uses when it
            // is one of them, so the row names the way out it marks.
            if default_route && !seen.default_route {
                seen.name = raw.name;
                seen.address = a.to_string();
                seen.default_route = true;
            }
            continue;
        }
        interfaces.push(LocalInterface {
            name: raw.name,
            address: a.to_string(),
            prefix: cidr.prefix(),
            subnet,
            hosts: cidr.host_count(),
            default_route,
        });
    }
    // Stable: the others keep the system's order.
    interfaces.sort_by_key(|i| !i.default_route);
    let gateway = default
        .gateway
        .filter(|g| !g.is_unspecified() && !g.is_loopback())
        .map(|g| g.to_string());
    LocalNetworks {
        interfaces,
        gateway,
    }
}

/// The default route in Linux's `/proc/net/route`: the interface and the
/// gateway of the lowest-metric route to 0.0.0.0/0 that is up and goes
/// through a gateway.
///
/// The kernel writes each address as the 32-bit number whose bytes in
/// memory are the address's octets, in hexadecimal, so they are read back
/// in this machine's byte order.
pub fn parse_proc_route(text: &str) -> Option<(String, Ipv4Addr)> {
    const RTF_UP: u32 = 0x1;
    const RTF_GATEWAY: u32 = 0x2;
    let hex = |s: &str| u32::from_str_radix(s, 16).ok();
    let mut best: Option<(u32, String, Ipv4Addr)> = None;
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 8 {
            continue;
        }
        let (Some(dest), Some(gw), Some(flags), Some(mask)) =
            (hex(f[1]), hex(f[2]), hex(f[3]), hex(f[7]))
        else {
            continue;
        };
        let Ok(metric) = f[6].parse::<u32>() else {
            continue;
        };
        if dest != 0 || mask != 0 || flags & (RTF_UP | RTF_GATEWAY) != RTF_UP | RTF_GATEWAY {
            continue;
        }
        if best.as_ref().is_some_and(|(m, _, _)| *m <= metric) {
            continue;
        }
        best = Some((metric, f[0].to_string(), Ipv4Addr::from(gw.to_ne_bytes())));
    }
    best.map(|(_, name, gw)| (name, gw))
}

/// The address this machine would send from to somewhere outside every
/// attached subnet: the one on the interface the default route leaves by.
/// Connecting a UDP socket picks the route and sends nothing.
#[cfg(not(target_os = "linux"))]
fn default_source() -> Option<Ipv4Addr> {
    let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // A documentation address: only the route to it is asked for.
    socket.connect((Ipv4Addr::new(198, 51, 100, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(a) if !a.is_unspecified() => Some(a),
        _ => None,
    }
}

/// Reads this machine's networks. Empty where the system would not say.
pub fn local_networks() -> LocalNetworks {
    let (addresses, default) = read_system();
    assemble(addresses, default)
}

#[cfg(target_os = "linux")]
fn read_system() -> (Vec<RawAddress>, Option<RawDefault>) {
    let default = std::fs::read_to_string("/proc/net/route")
        .ok()
        .and_then(|t| parse_proc_route(&t))
        .map(|(interface, gateway)| RawDefault {
            interface: Some(interface),
            source: None,
            gateway: Some(gateway),
        });
    (unix::addresses(), default)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn read_system() -> (Vec<RawAddress>, Option<RawDefault>) {
    let default = default_source().map(|source| RawDefault {
        interface: None,
        source: Some(source),
        gateway: None,
    });
    (unix::addresses(), default)
}

#[cfg(windows)]
fn read_system() -> (Vec<RawAddress>, Option<RawDefault>) {
    windows::read(default_source())
}

#[cfg(not(any(unix, windows)))]
fn read_system() -> (Vec<RawAddress>, Option<RawDefault>) {
    (Vec::new(), None)
}

#[cfg(unix)]
mod unix {
    use super::RawAddress;
    use std::ffi::CStr;
    use std::net::Ipv4Addr;

    /// Every IPv4 address on an interface that is up, from `getifaddrs`.
    pub fn addresses() -> Vec<RawAddress> {
        let mut out = Vec::new();
        let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: getifaddrs fills `head` with a list this function owns
        // until freeifaddrs; nothing below keeps a pointer into it.
        if unsafe { libc::getifaddrs(&mut head) } != 0 {
            return out;
        }
        let mut cursor = head;
        while !cursor.is_null() {
            // SAFETY: `cursor` is a node of the list getifaddrs returned.
            let entry = unsafe { &*cursor };
            cursor = entry.ifa_next;
            let up = entry.ifa_flags & (libc::IFF_UP as libc::c_uint) != 0;
            let loopback = entry.ifa_flags & (libc::IFF_LOOPBACK as libc::c_uint) != 0;
            if !up || loopback || entry.ifa_addr.is_null() || entry.ifa_netmask.is_null() {
                continue;
            }
            // SAFETY: both point at socket addresses inside the list.
            let (Some(address), Some(mask)) = (unsafe { ipv4(entry.ifa_addr, false) }, unsafe {
                ipv4(entry.ifa_netmask, true)
            }) else {
                continue;
            };
            let name = if entry.ifa_name.is_null() {
                String::new()
            } else {
                // SAFETY: a NUL-terminated name inside the list.
                unsafe { CStr::from_ptr(entry.ifa_name) }
                    .to_string_lossy()
                    .into_owned()
            };
            out.push(RawAddress {
                name,
                address,
                prefix: u32::from(mask).count_ones() as u8,
            });
        }
        // SAFETY: the list getifaddrs returned, freed once.
        unsafe { libc::freeifaddrs(head) };
        out
    }

    /// The IPv4 address in a socket address, if it is one.
    ///
    /// macOS writes a netmask with no family and only as many bytes as it
    /// needs (`sa_len`), so a mask is read up to its stated length and the
    /// rest taken as zero. The address sits four bytes in on both systems.
    ///
    /// # Safety
    /// `sa` points at a valid socket address.
    unsafe fn ipv4(sa: *const libc::sockaddr, mask: bool) -> Option<Ipv4Addr> {
        let family = i32::from(unsafe { (*sa).sa_family });
        if family != libc::AF_INET && !(mask && family == libc::AF_UNSPEC) {
            return None;
        }
        #[cfg(target_os = "linux")]
        let len = std::mem::size_of::<libc::sockaddr_in>();
        #[cfg(not(target_os = "linux"))]
        let len = usize::from(unsafe { (*sa).sa_len });
        let bytes = sa.cast::<u8>();
        let mut octets = [0u8; 4];
        for (i, octet) in octets.iter_mut().enumerate() {
            if 4 + i < len {
                *octet = unsafe { *bytes.add(4 + i) };
            }
        }
        Some(Ipv4Addr::from(octets))
    }
}

#[cfg(windows)]
mod windows {
    use super::{RawAddress, RawDefault};
    use std::net::Ipv4Addr;
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST,
        GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IF_TYPE_SOFTWARE_LOOPBACK,
        IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR, SOCKADDR_IN, SOCKET_ADDRESS};

    /// Every IPv4 address on an adapter that is up, and the gateway of the
    /// adapter holding `source`.
    pub fn read(source: Option<Ipv4Addr>) -> (Vec<RawAddress>, Option<RawDefault>) {
        let flags = GAA_FLAG_INCLUDE_GATEWAYS
            | GAA_FLAG_SKIP_ANYCAST
            | GAA_FLAG_SKIP_MULTICAST
            | GAA_FLAG_SKIP_DNS_SERVER;
        // Fifteen kilobytes is what the documentation suggests to start
        // with; the call says how much it needs when that is not enough.
        let mut size: u32 = 15 * 1024;
        let mut buffer: Vec<u64> = Vec::new();
        let mut done = false;
        for _ in 0..4 {
            buffer.resize((size as usize).div_ceil(8), 0);
            // SAFETY: the buffer is `size` bytes, aligned for the structure.
            let status = unsafe {
                GetAdaptersAddresses(
                    u32::from(AF_INET),
                    flags,
                    std::ptr::null(),
                    buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>(),
                    &mut size,
                )
            };
            if status == NO_ERROR {
                done = true;
                break;
            }
            if status != ERROR_BUFFER_OVERFLOW {
                break;
            }
        }
        let mut addresses = Vec::new();
        let mut default = source.map(|s| RawDefault {
            interface: None,
            source: Some(s),
            gateway: None,
        });
        if !done {
            return (addresses, default);
        }
        let mut adapter = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !adapter.is_null() {
            // SAFETY: a node of the list the call wrote into the buffer.
            let a = unsafe { &*adapter };
            adapter = a.Next;
            if a.OperStatus != IfOperStatusUp || a.IfType == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            let name = wide(a.FriendlyName);
            let mut holds_source = false;
            let mut unicast = a.FirstUnicastAddress;
            while !unicast.is_null() {
                // SAFETY: as above.
                let u = unsafe { &*unicast };
                unicast = u.Next;
                if let Some(address) = ipv4(&u.Address) {
                    holds_source |= Some(address) == source;
                    addresses.push(RawAddress {
                        name: name.clone(),
                        address,
                        prefix: u.OnLinkPrefixLength,
                    });
                }
            }
            if holds_source {
                let mut gateway = a.FirstGatewayAddress;
                while !gateway.is_null() {
                    // SAFETY: as above.
                    let g = unsafe { &*gateway };
                    gateway = g.Next;
                    if let Some(address) = ipv4(&g.Address) {
                        if let Some(d) = default.as_mut() {
                            d.gateway = Some(address);
                        }
                        break;
                    }
                }
            }
        }
        (addresses, default)
    }

    fn ipv4(address: &SOCKET_ADDRESS) -> Option<Ipv4Addr> {
        let sa: *const SOCKADDR = address.lpSockaddr;
        if sa.is_null() || (address.iSockaddrLength as usize) < std::mem::size_of::<SOCKADDR_IN>() {
            return None;
        }
        // SAFETY: a socket address of at least SOCKADDR_IN's size.
        unsafe {
            if (*sa).sa_family != AF_INET {
                return None;
            }
            let sin = &*(sa as *const SOCKADDR_IN);
            Some(Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr)))
        }
    }

    fn wide(text: *const u16) -> String {
        if text.is_null() {
            return String::new();
        }
        let mut len = 0;
        // SAFETY: a NUL-terminated wide string the call wrote.
        unsafe {
            while *text.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `/proc/net/route` as a Linux machine wrote it, the addresses replaced
    /// with documentation ones (192.0.2.0/24, gateway 192.0.2.1) and a
    /// second, higher-metric default and a container bridge added in the
    /// same shape.
    const PROC_ROUTE: &str = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT                                                       \n\
ens18\t00000000\t010200C0\t0003\t0\t0\t100\t00000000\t0\t0\t0                                                                            \n\
ens18\t000200C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0                                                                            \n\
ens18\t010200C0\t00000000\t0005\t0\t0\t100\tFFFFFFFF\t0\t0\t0                                                                            \n\
wlan0\t00000000\t016433C6\t0003\t0\t0\t600\t00000000\t0\t0\t0                                                                            \n\
docker0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0                                                                            \n";

    #[test]
    fn the_linux_default_route_is_the_lowest_metric_one() {
        // Read in this machine's byte order, as the kernel wrote it; the
        // fixture is a little-endian machine's.
        if cfg!(target_endian = "little") {
            assert_eq!(
                parse_proc_route(PROC_ROUTE),
                Some(("ens18".to_string(), Ipv4Addr::new(192, 0, 2, 1)))
            );
        }
    }

    #[test]
    fn a_table_with_no_default_route_has_none() {
        let header = PROC_ROUTE.lines().next().unwrap();
        let no_default = format!(
            "{header}\nens18\t000200C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n\
             ens18\t00000000\t010200C0\t0001\t0\t0\t100\t00000000\t0\t0\t0\n"
        );
        // The second line is a default without the gateway flag: not one.
        assert_eq!(parse_proc_route(&no_default), None);
        assert_eq!(parse_proc_route(""), None);
        assert_eq!(parse_proc_route("Iface\tDestination\ngarbage\n"), None);
    }

    fn raw(name: &str, address: [u8; 4], prefix: u8) -> RawAddress {
        RawAddress {
            name: name.into(),
            address: Ipv4Addr::from(address),
            prefix,
        }
    }

    #[test]
    fn the_default_routes_subnet_comes_first_and_the_rest_keep_their_order() {
        let nets = assemble(
            vec![
                raw("lo", [127, 0, 0, 1], 8),
                raw("docker0", [172, 17, 0, 1], 16),
                raw("wlan0", [198, 51, 100, 20], 24),
                raw("eth0", [192, 0, 2, 10], 24),
            ],
            Some(RawDefault {
                interface: Some("eth0".into()),
                source: None,
                gateway: Some(Ipv4Addr::new(192, 0, 2, 1)),
            }),
        );
        let subnets: Vec<_> = nets.interfaces.iter().map(|i| i.subnet.as_str()).collect();
        assert_eq!(
            subnets,
            vec!["192.0.2.0/24", "172.17.0.0/16", "198.51.100.0/24"]
        );
        assert!(nets.interfaces[0].default_route);
        assert_eq!(nets.interfaces[0].address, "192.0.2.10");
        assert_eq!(nets.interfaces[0].hosts, 254);
        assert!(nets.interfaces[1..].iter().all(|i| !i.default_route));
        assert_eq!(nets.gateway.as_deref(), Some("192.0.2.1"));
    }

    #[test]
    fn the_default_interface_can_be_known_by_its_source_address() {
        let nets = assemble(
            vec![
                raw("Ethernet", [198, 51, 100, 20], 24),
                raw("Wi-Fi", [192, 0, 2, 10], 24),
            ],
            Some(RawDefault {
                interface: None,
                source: Some(Ipv4Addr::new(192, 0, 2, 10)),
                gateway: None,
            }),
        );
        assert_eq!(nets.interfaces[0].name, "Wi-Fi");
        assert!(nets.interfaces[0].default_route);
        assert_eq!(nets.gateway, None, "no gateway is made up");
    }

    #[test]
    fn nothing_that_cannot_be_swept_is_offered() {
        let nets = assemble(
            vec![
                raw("lo", [127, 0, 0, 1], 8),
                raw("eth0", [169, 254, 7, 7], 16),
                raw("tun0", [198, 51, 100, 9], 32),
                raw("corp", [10, 1, 2, 3], 8),
                raw("eth1", [192, 0, 2, 10], 24),
                raw("eth1", [192, 0, 2, 11], 24),
                raw("p2p", [203, 0, 113, 4], 31),
            ],
            None,
        );
        let subnets: Vec<_> = nets.interfaces.iter().map(|i| i.subnet.as_str()).collect();
        assert_eq!(
            subnets,
            vec!["192.0.2.0/24", "203.0.113.4/31"],
            "loopback, link-local, a lone /32 and a /8 are left out; one subnet once"
        );
        assert_eq!(nets.gateway, None);
        assert_eq!(assemble(Vec::new(), None), LocalNetworks::default());
    }

    #[test]
    fn a_subnet_on_two_interfaces_is_named_by_the_one_the_default_route_uses() {
        // Wired and wireless on the same subnet, the wireless listed second
        // but carrying the default route: the one row says so.
        let nets = assemble(
            vec![
                raw("eth0", [192, 0, 2, 10], 24),
                raw("wlan0", [192, 0, 2, 20], 24),
            ],
            Some(RawDefault {
                interface: Some("wlan0".into()),
                source: None,
                gateway: Some(Ipv4Addr::new(192, 0, 2, 1)),
            }),
        );
        assert_eq!(nets.interfaces.len(), 1);
        assert_eq!(nets.interfaces[0].name, "wlan0");
        assert_eq!(nets.interfaces[0].address, "192.0.2.20");
        assert!(nets.interfaces[0].default_route);
    }

    #[test]
    fn the_wire_format_is_what_the_frontend_reads() {
        let nets = assemble(
            vec![raw("eth0", [192, 0, 2, 10], 24)],
            Some(RawDefault {
                interface: Some("eth0".into()),
                source: None,
                gateway: Some(Ipv4Addr::new(192, 0, 2, 1)),
            }),
        );
        assert_eq!(
            serde_json::to_string(&nets).unwrap(),
            concat!(
                r#"{"interfaces":[{"name":"eth0","address":"192.0.2.10","prefix":24,"#,
                r#""subnet":"192.0.2.0/24","hosts":254,"defaultRoute":true}],"#,
                r#""gateway":"192.0.2.1"}"#
            )
        );
    }

    #[test]
    fn this_machine_is_read_without_failing() {
        // What the build machine has is not fixed, so only the shape is
        // held: every subnet offered can be swept, the default route's
        // first where there is one, and no loopback.
        let nets = local_networks();
        for i in &nets.interfaces {
            assert!(
                crate::sweep::parse_sweepable_cidr(&i.subnet).is_ok(),
                "{i:?}"
            );
            assert!(!i.address.starts_with("127."), "{i:?}");
        }
        let defaults = nets.interfaces.iter().filter(|i| i.default_route).count();
        if defaults > 0 {
            assert!(nets.interfaces[0].default_route);
        }
    }
}
