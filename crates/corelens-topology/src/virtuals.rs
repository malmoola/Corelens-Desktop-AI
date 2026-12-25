//! The addresses each collected device answers for that are nobody's own,
//! from its tables: first-hop redundancy groups, the anycast gateway of a
//! VXLAN fabric, virtual IPs and translations, and the virtual routers its
//! ARP table names. An address register counts them as in use.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr};

use corelens_discover::virtual_address::{heard, VirtualAddress};

use crate::filters::dialects;
use crate::identity::Identities;
use crate::ifname::{canonical_in, parse, Class, Dialect};
use crate::model::*;

/// Each collected node's into `graph.details`.
pub fn virtual_addresses(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    let mut found: BTreeMap<String, Vec<VirtualAddress>> = BTreeMap::new();
    for d in devices {
        let Some(node) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        let dialect = Dialect::of(d.os.as_deref());
        let list = found.entry(node.clone()).or_default();
        list.extend(redundancy_groups(d, dialect));
        // A translation to an interface's own address is that interface's.
        let mine = graph.node(node).map_or(&[][..], |n| n.addresses.as_slice());
        let own: BTreeSet<&str> = mine.iter().map(|(ip, ..)| ip.as_str()).collect();
        let on: Vec<(Ipv4Addr, u32)> = mine
            .iter()
            .filter_map(|(ip, _, len, _)| Some((ip.parse().ok()?, u32::from((*len)?))))
            .collect();
        list.extend(
            translations(d, &on)
                .into_iter()
                .filter(|v| v.to.is_some() || !own.contains(v.address.as_str())),
        );
        let arp: Vec<(&str, IpAddr, Option<String>)> = d
            .rows("arp")
            .iter()
            .filter_map(|r| {
                let ip = r.get("ip")?.trim().parse().ok()?;
                let on = r.get("interface").map(|i| canonical_in(dialect, i));
                Some((r.get("mac")?, ip, on.filter(|i| !i.is_empty())))
            })
            .collect();
        list.extend(heard(arp));
    }
    for (node, address) in anycast(devices, graph, ids) {
        found.entry(node).or_default().push(address);
    }
    for (node, list) in found {
        // One address, or one span, once: by the table that says most of it,
        // which the tables above are read in the order of.
        let mut seen = BTreeSet::new();
        let mut kept: Vec<VirtualAddress> = list
            .into_iter()
            .filter(|v| seen.insert((v.address.clone(), v.to.clone())))
            .collect();
        kept.sort();
        if !kept.is_empty() {
            graph.details.entry(node).or_default().virtual_addresses = kept;
        }
    }
}

/// The virtual address of each group in the redundancy tables, IPv4 and IPv6.
fn redundancy_groups(d: &DeviceIn, dialect: Dialect) -> Vec<VirtualAddress> {
    let mut out = Vec::new();
    for r in d.rows("fhrp") {
        let said = r.get("proto").unwrap_or("").trim().to_ascii_lowercase();
        let kind = ["hsrp", "vrrp", "glbp", "magp"]
            .into_iter()
            .find(|p| said.starts_with(p))
            .unwrap_or("gateway");
        for ip in r.get("vip").unwrap_or("").split(',').filter_map(host) {
            out.push(VirtualAddress {
                address: ip.to_string(),
                to: None,
                kind: kind.into(),
                group: r
                    .get("group")
                    .map(|g| g.trim().to_string())
                    .filter(|g| !g.is_empty()),
                interface: r
                    .get("interface")
                    .map(|i| canonical_in(dialect, i))
                    .filter(|i| !i.is_empty()),
                name: None,
                own: true,
            });
        }
    }
    out
}

/// The addresses a device answers for because it translates them: what a
/// rule's traffic is aimed at before it is translated, and what its source
/// becomes. The hosts behind them are devices of their own. `on` is the
/// device's own addresses, each with its network's length.
fn translations(d: &DeviceIn, on: &[(Ipv4Addr, u32)]) -> Vec<VirtualAddress> {
    let mut out = Vec::new();
    for r in d.rows("nat_rule") {
        let extra = |k: &str| r.extra.get(k).and_then(|v| v.as_str()).map(str::trim);
        // An ASA rule marked `inactive`, a FortiGate object switched off.
        if extra("inactive").is_some_and(|v| !v.is_empty()) || extra("status") == Some("disable") {
            continue;
        }
        let vip = r
            .get("type")
            .is_some_and(|t| t.trim().to_ascii_lowercase().starts_with("vip"));
        let name = extra("name")
            .or_else(|| r.get("seq").map(str::trim))
            .filter(|n| !n.is_empty() && !n.chars().all(|c| c.is_ascii_digit()))
            .map(str::to_string);
        let mut put = |kind: &str, spans: Vec<(Ipv4Addr, Ipv4Addr)>| {
            for (from, to) in spans.into_iter().filter_map(|s| usable(s, on)) {
                out.push(VirtualAddress {
                    address: from.to_string(),
                    to: (to != from).then(|| to.to_string()),
                    kind: kind.into(),
                    group: None,
                    interface: None,
                    name: name.clone(),
                    own: true,
                });
            }
        };
        let changes = |was: Option<&str>, now: Option<&str>| {
            now.is_some_and(|n| !n.trim().is_empty() && was.map(str::trim) != Some(n.trim()))
        };
        let dynamic = [r.get("type"), extra("translate_to")]
            .into_iter()
            .flatten()
            .any(|t| t.to_ascii_lowercase().contains("dynamic"));
        let held = |shown: &str, real: Option<&str>| {
            let real = real.filter(|_| !dynamic).unwrap_or("");
            spans(&without_mappings(shown, real, on))
        };
        // A server load balancer names its servers apart from the address.
        if vip || changes(r.get("orig_dst"), r.get("trans_dst")) {
            let shown = r.get("orig_dst").unwrap_or("");
            if vip {
                put("vip", spans(shown));
            } else {
                // Traffic to more than a network of hosts is matched and
                // turned elsewhere, not answered for address by address.
                let few =
                    |(from, to): &(Ipv4Addr, Ipv4Addr)| u32::from(*to) - u32::from(*from) < 256;
                let shown = held(shown, r.get("trans_dst"));
                put("nat", shown.into_iter().filter(few).collect());
            }
        }
        if changes(r.get("orig_src"), r.get("trans_src")) {
            let becomes = r.get("trans_src").unwrap_or("");
            // A FortiGate's pool gives its first and its last address apart.
            match extra("endip") {
                Some(last) => put("nat", spans(&format!("{becomes}-{last}"))),
                None => put("nat", held(becomes, r.get("orig_src"))),
            }
        }
        // IOS lists each translation it holds: the address a host inside is
        // known by outside, and the one an outside host is known by inside.
        for (shown, real) in [
            ("inside_global_ip", "inside_local_ip"),
            ("outside_local_ip", "outside_global_ip"),
        ] {
            if changes(extra(real), extra(shown)) {
                put("nat", spans(extra(shown).unwrap_or("")));
            }
        }
    }
    out
}

/// The addresses several ends of a VXLAN fabric share by design: the gateway
/// each leaf answers as, on the VLAN interface of one VXLAN segment, and the
/// address the two switches of a pair tunnel from, on a loopback. The tables
/// have to say so. One address on two devices is a fault anywhere else, on a
/// leaf's management or peer-link VLAN as on any other interface.
fn anycast(
    devices: &[&DeviceIn],
    graph: &Graph,
    ids: &Identities,
) -> Vec<(String, VirtualAddress)> {
    let dialect = dialects(devices, ids);
    let mut segments: BTreeMap<&str, BTreeMap<u32, u32>> = BTreeMap::new();
    for d in devices {
        if let Some(node) = ids.of_device.get(&d.device_id) {
            segments.entry(node).or_default().extend(vlan_segments(d));
        }
    }
    let mut holders: BTreeMap<&str, Vec<(&Node, &str)>> = BTreeMap::new();
    for n in graph.nodes.iter().filter(|n| n.kind == NodeKind::Collected) {
        for (ip, on, ..) in &n.addresses {
            let list = holders.entry(ip).or_default();
            if !list.iter().any(|(had, _)| had.id == n.id) {
                list.push((n, on.as_deref().unwrap_or("")));
            }
        }
    }
    let vxlan = |o: &&Overlay| o.kind == "vxlan";
    let mut out = Vec::new();
    for (ip, list) in holders.iter().filter(|(_, l)| l.len() > 1) {
        let tunnelled = graph.overlays.iter().filter(vxlan).any(|o| {
            [&o.local_ip, &o.remote_ip]
                .into_iter()
                .flatten()
                .any(|a| a == ip)
        });
        let class = |n: &Node, on: &str| {
            parse(dialect.get(&n.id).copied().unwrap_or(Dialect::Other), on).class
        };
        let segment = |n: &Node, on: &str| {
            let vlan = on.trim_start_matches(|c: char| !c.is_ascii_digit());
            (class(n, on) == Class::Vlan)
                .then(|| segments.get(n.id.as_str())?.get(&vlan.parse().ok()?))
                .flatten()
        };
        for (n, on) in list {
            let shared_with = |same: &dyn Fn(&Node, &str) -> bool| {
                list.iter().any(|(m, on)| m.id != n.id && same(m, on))
            };
            let mine = segment(n, on);
            let kind = if mine.is_some() && shared_with(&|m, on| segment(m, on) == mine) {
                "anycast-gateway"
            } else if tunnelled
                && class(n, on) == Class::Loopback
                && shared_with(&|m, on| class(m, on) == Class::Loopback && paired(n, m))
            {
                "anycast"
            } else {
                continue;
            };
            let d = dialect.get(&n.id).copied().unwrap_or(Dialect::Other);
            out.push((
                n.id.clone(),
                VirtualAddress {
                    address: ip.to_string(),
                    to: None,
                    kind: kind.into(),
                    group: None,
                    interface: Some(canonical_in(d, on)),
                    name: None,
                    own: true,
                },
            ));
        }
    }
    out
}

/// Whether two devices are the two of one vPC, MLAG or VSX pair.
fn paired(a: &Node, b: &Node) -> bool {
    let names = |x: &Node, y: &Node| x.pair.as_ref().is_some_and(|(_, peer)| *peer == y.id);
    names(a, b) || names(b, a)
}

/// The VXLAN segment (VNI) each of a device's VLANs is mapped to: NX-OS's
/// `show nve vni` writes the VLAN as `L2 [100]`, and EOS's `show vxlan vni`
/// lists a `vlan` under each VNI.
fn vlan_segments(d: &DeviceIn) -> BTreeMap<u32, u32> {
    let mut out = BTreeMap::new();
    for r in d.rows("tunnel") {
        let on_nxos = || -> Option<(u32, u32)> {
            let vlan = r.get("kind")?.trim().strip_prefix("L2")?.trim();
            let vlan = vlan.strip_prefix('[')?.strip_suffix(']')?;
            Some((
                vlan.trim().parse().ok()?,
                r.get("name")?.trim().parse().ok()?,
            ))
        };
        out.extend(on_nxos());
        if r.get("name") == Some("vniBindings") {
            out.extend(r.extra.iter().filter_map(|(k, v)| {
                let vni = k.strip_suffix("_vlan")?.parse().ok()?;
                Some((u32::try_from(v.as_u64()?).ok()?, vni))
            }));
        }
    }
    out
}

/// One address, with its prefix length or its port taken off.
fn host(text: &str) -> Option<IpAddr> {
    let t = text.trim();
    let t = t.split('/').next().unwrap_or(t);
    t.parse::<IpAddr>().ok().filter(|a| !a.is_unspecified())
}

/// The network of a prefix length an address is on, first and last address.
fn network(ip: Ipv4Addr, len: u32) -> (Ipv4Addr, Ipv4Addr) {
    let hosts = u32::MAX.checked_shr(len).unwrap_or(0);
    let ip = u32::from(ip);
    (Ipv4Addr::from(ip & !hosts), Ipv4Addr::from(ip | hosts))
}

fn overlaps(from: Ipv4Addr, to: Ipv4Addr, ip: Ipv4Addr, len: u32) -> bool {
    let (first, last) = network(ip, len);
    from <= last && first <= to
}

/// A span without the network and broadcast address of a network the device
/// is on: a pool written as that whole network holds its hosts.
fn usable(
    (mut from, mut to): (Ipv4Addr, Ipv4Addr),
    on: &[(Ipv4Addr, u32)],
) -> Option<(Ipv4Addr, Ipv4Addr)> {
    if from == to {
        return Some((from, to));
    }
    for (first, last) in on
        .iter()
        .filter(|(_, l)| *l < 31)
        .map(|(i, l)| network(*i, *l))
    {
        if from == first {
            from = Ipv4Addr::from(u32::from(from) + 1);
        }
        if to == last {
            to = Ipv4Addr::from(u32::from(to) - 1);
        }
    }
    (from <= to).then_some((from, to))
}

/// A field without the networks that are each mapped to one of the same
/// length, host for host, in the other field: a mapping between two networks
/// is no addresses held. One the device is on stays, for the device answers
/// there for each of its addresses.
fn without_mappings(shown: &str, real: &str, on: &[(Ipv4Addr, u32)]) -> String {
    let length = |part: &str| -> Option<u32> { part.split_once('/')?.1.trim().parse().ok() };
    let parts: Vec<&str> = shown.split(',').collect();
    let others: Vec<&str> = real.split(',').collect();
    let mapped = |i: usize, part: &str| {
        parts.len() == others.len()
            && length(part).is_some_and(|l| l < 32)
            && length(part) == length(others[i])
            && !spans(part)
                .iter()
                .any(|(from, to)| on.iter().any(|(ip, len)| overlaps(*from, *to, *ip, *len)))
    };
    let kept: Vec<&str> = parts
        .iter()
        .enumerate()
        .filter(|(i, part)| !mapped(*i, part))
        .map(|(_, part)| *part)
        .collect();
    kept.join(",")
}

/// The widest span taken for a pool of addresses.
const WIDEST: u32 = 65_536;

/// The IPv4 addresses a rule's field names, each as a span: one host, a
/// range, or a whole network. A name, an interface and what is wider than a
/// /16, which no pool is, are none.
fn spans(text: &str) -> Vec<(Ipv4Addr, Ipv4Addr)> {
    let v4 = |t: &str| {
        t.trim()
            .parse::<Ipv4Addr>()
            .ok()
            .filter(|a| !a.is_unspecified())
    };
    text.split(',')
        .filter_map(|part| {
            let part = part.trim();
            if let Some((a, b)) = part.split_once('-') {
                let (a, b) = (v4(a)?, v4(b)?);
                return (a <= b && u32::from(b) - u32::from(a) < WIDEST).then_some((a, b));
            }
            let Some((a, len)) = part.split_once('/') else {
                let one = v4(part)?;
                return Some((one, one));
            };
            let (a, len) = (v4(a)?, len.trim().parse::<u32>().ok().filter(|l| *l <= 32)?);
            let hosts = u32::MAX.checked_shr(len).unwrap_or(0);
            // An ASA writes an interface's address with its network's length.
            if u32::from(a) & hosts != 0 {
                return Some((a, a));
            }
            (hosts < WIDEST).then(|| (a, Ipv4Addr::from(u32::from(a) | hosts)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(field: &str) -> Vec<String> {
        spans(field)
            .into_iter()
            .map(|(a, b)| {
                if a == b {
                    a.to_string()
                } else {
                    format!("{a}-{b}")
                }
            })
            .collect()
    }

    /// Rows as the collector stores them: NX-OS's from the simulated fabric,
    /// EOS's from the shape Arista documents for `show vxlan vni | json`.
    #[test]
    fn a_vlan_s_segment_is_read_from_nx_os_and_from_eos() {
        let row = |name: &str, kind: &str, extra: serde_json::Value| Row {
            command: "show_vni".into(),
            columns: [("name", name), ("kind", kind)]
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: extra.as_object().cloned().unwrap(),
            at: None,
        };
        let of = |rows| {
            vlan_segments(&DeviceIn {
                device_id: "l1".into(),
                host: "192.0.2.1".into(),
                os: None,
                role: None,
                prompt: String::new(),
                version_text: String::new(),
                tables: [("tunnel".to_string(), rows)].into(),
            })
        };
        let none = serde_json::json!({});
        assert_eq!(
            of(vec![
                row("10100", "L2 [100]", none.clone()),
                row("50001", "L3 [ERP]", none),
            ]),
            [(100, 10100)].into()
        );
        assert_eq!(
            of(vec![
                row(
                    "vniBindings",
                    "",
                    serde_json::json!({"10100_vlan": 100, "10100_dynamic_vlan": false, "10100_source": "static"}),
                ),
                row(
                    "vniBindingsToVrf",
                    "",
                    serde_json::json!({"50001_vlan": 4093})
                ),
            ]),
            [(100, 10100)].into()
        );
    }

    #[test]
    fn a_rule_s_field_is_read_as_the_addresses_it_names() {
        assert_eq!(read("198.51.100.12/32"), ["198.51.100.12"]);
        assert_eq!(
            read("198.51.100.64/28, 203.0.113.4"),
            ["198.51.100.64-198.51.100.79", "203.0.113.4"]
        );
        // An interface's address with its network's length is one address.
        assert_eq!(read("198.51.100.10/24"), ["198.51.100.10"]);
        assert_eq!(
            read("203.0.113.20-203.0.113.21"),
            ["203.0.113.20-203.0.113.21"]
        );
        // A pool wider than a /24 is a pool.
        assert_eq!(
            read("203.0.112.10-203.0.113.250"),
            ["203.0.112.10-203.0.113.250"]
        );
        for none in [
            "",
            "any",
            "interface",
            "DMZ-WEB",
            "10.0.0.0/8",
            "1.0.0.0-223.255.255.255",
            "0.0.0.0",
            "---",
        ] {
            assert!(read(none).is_empty(), "{none}");
        }
    }
}
