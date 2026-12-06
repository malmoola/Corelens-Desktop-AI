//! Access lists beyond what the ntc templates read, and where each list
//! applies.
//!
//! **Built from vendor documentation, not from captured devices.** NX-OS's
//! `show access-lists` and EOS's `show ip access-lists` are read from the
//! layouts in Cisco's Nexus security configuration guides and Arista's EOS
//! manual; the ntc templates for them read neither a hit count nor a list
//! of ports, so a rule's hits were lost. The bindings are read from the
//! configuration as the IOS, NX-OS and EOS configuration guides write it
//! (`ip access-group`, `ipv6 traffic-filter`, `access-class` on the terminal
//! lines, `ntp access-group`), and IOS's IPv6 bindings from `show ipv6
//! interface` as its command reference prints it. None has met a device.

use serde_json::{json, Map, Value};

/// The port tests a rule's end can carry.
const PORT_OPS: &[&str] = &["eq", "neq", "lt", "gt"];

/// The words that end an EOS rule's port list: what may follow a rule's
/// ends, as the IOS, NX-OS and EOS access-list references list it. EOS
/// prints several ports in one rule (`eq ssh telnet www netconf-ssh
/// gnmi`), named by any of the many services it knows, so a port list runs
/// until one of these words or the start of the rule's other end, not
/// until a name it does not know.
const MODIFIERS: &[&str] = &[
    // What a rule logs, counts or tracks.
    "log",
    "log-input",
    "tracked",
    "count",
    "counters",
    // TCP flags and state.
    "established",
    "ack",
    "fin",
    "psh",
    "rst",
    "syn",
    "urg",
    "match-all",
    "match-any",
    "tcp-flags-mask",
    "tcp-option-length",
    // Header fields after the ends, IPv6 extension headers among them.
    "ttl",
    "hop-limit",
    "dscp",
    "precedence",
    "tos",
    "ecn",
    "fragments",
    "option",
    "packet-length",
    "vlan",
    "inner",
    "cos",
    "nexthop-group",
    "flow-label",
    "routing",
    "dest-option",
    "hbh",
    "auth",
    "mobility",
    "undetermined-transport",
    "sequence",
    "nve",
    // What a rule does besides permitting or denying, and when.
    "time-range",
    "reflect",
    "redirect",
    "set-erspan-dscp",
    "set-erspan-gre-proto",
    "capture",
    "udf",
    "http-method",
    "telemetry_queue",
    "telemetry_path",
    "loggable",
];

fn is_v4(s: &str) -> bool {
    s.parse::<std::net::Ipv4Addr>().is_ok()
}

/// `0200.0000.0001`, a MAC as Cisco and Arista write it.
fn is_mac(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| p.len() == 4 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Whether a word starts one end of a rule rather than naming its protocol.
fn starts_end(w: &str) -> bool {
    matches!(w, "any" | "host" | "addrgroup" | "object-group")
        || w.contains('.')
        || w.contains('/')
        || w.contains(':')
}

/// One end of a rule from `w[*i..]`: `any`, `host <a>`, `<a>/<len>`,
/// `<a> <wildcard>`, a lone address, or an address group, written as the
/// IOS readers write it — a host as `/32` or `/128`, a contiguous wildcard
/// as its prefix, a group as `object-group <name>`.
fn end(w: &[&str], i: &mut usize) -> Option<String> {
    let t = *w.get(*i)?;
    let host = |a: &str| {
        if a.contains(':') {
            format!("{}/128", a.to_ascii_lowercase())
        } else {
            format!("{a}/32")
        }
    };
    let out = match t {
        "any" => {
            *i += 1;
            "any".to_string()
        }
        "host" => {
            let a = w.get(*i + 1)?;
            *i += 2;
            host(a)
        }
        "addrgroup" | "object-group" => {
            let g = w.get(*i + 1)?;
            *i += 2;
            format!("object-group {g}")
        }
        p if p.contains('/') && (p.contains('.') || p.contains(':')) => {
            *i += 1;
            p.to_ascii_lowercase()
        }
        a if is_v4(a) => match w.get(*i + 1).filter(|x| is_v4(x)) {
            Some(wild) => {
                *i += 2;
                match crate::tables::wildcard_len(wild) {
                    Some(len) => format!("{a}/{len}"),
                    None => format!("{a} {wild}"),
                }
            }
            None => {
                *i += 1;
                host(a)
            }
        },
        a if a.parse::<std::net::Ipv6Addr>().is_ok() => {
            *i += 1;
            host(a)
        }
        _ => return None,
    };
    Some(out)
}

/// The port test after an end, when there is one: `eq 22`, `eq ssh telnet
/// www`, `neq 22 23`, `range 1024 65535`, `portgroup <name>`. `lt` and `gt`
/// take one port; where the platform lists `several` (EOS), `eq` and `neq`
/// take as many as follow, up to a modifier or the next end.
fn ports(w: &[&str], i: &mut usize, several: bool) -> Option<String> {
    match w.get(*i).copied() {
        Some(op) if PORT_OPS.contains(&op) => {
            let first = w.get(*i + 1)?;
            *i += 2;
            let mut spec = vec![op.to_string(), first.to_string()];
            if several && matches!(op, "eq" | "neq") {
                while let Some(more) = w.get(*i).filter(|x| {
                    !MODIFIERS.contains(x)
                        && !starts_end(x)
                        && !PORT_OPS.contains(x)
                        && !matches!(**x, "range" | "portgroup")
                }) {
                    spec.push(more.to_string());
                    *i += 1;
                }
            }
            Some(spec.join(" "))
        }
        Some("range") => {
            let (a, b) = (w.get(*i + 1)?, w.get(*i + 2)?);
            *i += 3;
            Some(format!("range {a} {b}"))
        }
        Some("portgroup") => {
            let g = w.get(*i + 1)?;
            *i += 2;
            Some(format!("portgroup {g}"))
        }
        _ => None,
    }
}

/// A MAC rule's end: `any`, `host <mac>` or `<mac> <mask>`.
fn mac_end(w: &[&str], i: &mut usize) -> Option<String> {
    match *w.get(*i)? {
        "any" => {
            *i += 1;
            Some("any".into())
        }
        "host" => {
            let m = w.get(*i + 1)?;
            *i += 2;
            Some(m.to_ascii_lowercase())
        }
        m if is_mac(m) => match w.get(*i + 1).filter(|x| is_mac(x)) {
            Some(mask) => {
                *i += 2;
                Some(format!(
                    "{} {}",
                    m.to_ascii_lowercase(),
                    mask.to_ascii_lowercase()
                ))
            }
            None => {
                *i += 1;
                Some(m.to_ascii_lowercase())
            }
        },
        _ => None,
    }
}

/// The hit count a rule's line ends with — NX-OS's `[match=1482]`, EOS's
/// `[match 1482 packets, 0:00:05 ago]` — and the line without it.
fn take_hits(body: &str) -> (String, Option<String>) {
    let Some(at) = body.find("[match") else {
        return (body.to_string(), None);
    };
    let rest = &body[at + "[match".len()..];
    let close = rest
        .find(']')
        .map(|c| at + "[match".len() + c + 1)
        .unwrap_or(body.len());
    let n: String = rest
        .trim_start_matches(['=', ' '])
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let line = format!("{} {}", &body[..at], &body[close..]);
    (line.trim().to_string(), (!n.is_empty()).then_some(n))
}

/// One rule as a row of the `acl` table: the list, its family (`ipv4`,
/// `ipv6`, `mac`), the sequence number, the action, the protocol, each end
/// with its port test, the hit count, and whatever follows the ends
/// (`log`, `established`, `ttl eq 255`) as `modifiers`. A remark is no rule.
fn rule(name: &str, kind: &str, seq: &str, body: &str, several_ports: bool) -> Option<Value> {
    let (body, hits) = take_hits(body);
    let w: Vec<&str> = body.split_whitespace().collect();
    let action = *w.first()?;
    if action == "remark" || w.len() < 2 {
        return None;
    }
    let mut row = Map::new();
    row.insert("acl_name".into(), json!(name));
    row.insert("acl_type".into(), json!(kind));
    row.insert("seq".into(), json!(seq));
    row.insert("action".into(), json!(action));
    let mut i = 1;
    if kind == "mac" {
        let src = mac_end(&w, &mut i)?;
        let dst = mac_end(&w, &mut i)?;
        row.insert("src".into(), json!(src));
        row.insert("dst".into(), json!(dst));
        // The EtherType or protocol name, when the rule names one.
        if let Some(p) = w.get(i).filter(|p| !matches!(**p, "log" | "vlan" | "cos")) {
            row.insert("protocol".into(), json!(p));
            i += 1;
        }
    } else {
        // A standard list names its one end and no protocol.
        let standard = w.get(1).is_some_and(|x| starts_end(x));
        if !standard {
            row.insert("protocol".into(), json!(w.get(1)?));
            i = 2;
        }
        let src = end(&w, &mut i)?;
        row.insert("src".into(), json!(src));
        if let Some(p) = ports(&w, &mut i, several_ports) {
            row.insert("src_port_spec".into(), json!(p));
        }
        if !standard {
            let dst = end(&w, &mut i)?;
            row.insert("dst".into(), json!(dst));
            if let Some(p) = ports(&w, &mut i, several_ports) {
                row.insert("dst_port_spec".into(), json!(p));
            }
        }
    }
    if i < w.len() {
        row.insert("modifiers".into(), json!(w[i..].join(" ")));
    }
    if let Some(n) = hits {
        row.insert("hits".into(), json!(n));
    }
    Some(Value::Object(row))
}

/// A rule line inside a list: its sequence number and the rest.
fn numbered(line: &str) -> Option<(&str, &str)> {
    let (seq, rest) = line.trim().split_once(char::is_whitespace)?;
    seq.chars()
        .all(|c| c.is_ascii_digit())
        .then_some((seq, rest.trim()))
}

/// NX-OS `show access-lists`: every IPv4, IPv6 and MAC access list, a row
/// per rule. A list is headed `IP access list <name>` (`IPv6 …`, `MAC …`)
/// and its rules follow, indented, each `<seq> <action> …`, with
/// `[match=<n>]` at the end when the list keeps `statistics per-entry`.
/// Layout from the Nexus 9000 security configuration guide's examples, not
/// from a captured switch.
pub fn nxos_access_lists(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut list: Option<(String, &str)> = None;
    for line in raw.replace("\r\n", "\n").lines() {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with(char::is_whitespace) {
            let t = line.trim();
            list = [
                ("IP access list ", "ipv4"),
                ("IPv6 access list ", "ipv6"),
                ("MAC access list ", "mac"),
            ]
            .into_iter()
            .find_map(|(p, kind)| {
                t.strip_prefix(p)
                    .and_then(|n| n.split_whitespace().next())
                    .map(|n| (n.to_string(), kind))
            });
            continue;
        }
        let (Some((name, kind)), Some((seq, body))) = (&list, numbered(line)) else {
            continue;
        };
        // NX-OS's `eq` takes one port.
        out.extend(rule(name, kind, seq, body, false));
    }
    out
}

/// EOS `show ip access-lists`, `show ipv6 access-lists` and `show mac
/// access-lists`: a row per
/// rule. A list is headed `IP Access List <name>` (`IPV6 Access List`,
/// `Standard IP Access List`, `MAC Access List`, with `[readonly]` after a
/// system list) and its rules follow, indented, each `<seq> <action> …`,
/// with `[match <n> packets, <time> ago]` at the end when the list keeps
/// `counters per-entry`. The totals and interfaces printed under a list are
/// not rules. Layout from the EOS manual's examples, not from a captured
/// switch; the ntc template reads neither the counter nor a list of ports.
pub fn eos_access_lists(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut list: Option<(String, &str, bool)> = None;
    for line in raw.replace("\r\n", "\n").lines() {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with(char::is_whitespace) {
            let lower = line.trim().to_ascii_lowercase();
            list = lower.find("access list ").and_then(|at| {
                let name = line.trim()[at + "access list ".len()..]
                    .split_whitespace()
                    .next()?
                    .to_string();
                let head = &lower[..at];
                let kind = if head.contains("ipv6") {
                    "ipv6"
                } else if head.contains("mac") {
                    "mac"
                } else {
                    "ipv4"
                };
                Some((name, kind, head.contains("standard")))
            });
            continue;
        }
        let (Some((name, kind, standard)), Some((seq, body))) = (&list, numbered(line)) else {
            continue;
        };
        if let Some(Value::Object(mut row)) = rule(name, kind, seq, body, true) {
            if *standard {
                row.insert("standard".into(), json!(true));
            }
            out.push(Value::Object(row));
        }
    }
    out
}

/// What a configuration section is, for the access lists inside it.
enum Context {
    None,
    /// An interface: its lists filter traffic through it.
    Interface(String),
    /// The terminal lines (`line vty 0 4`), an EOS `management ssh`
    /// block, or a control plane: its lists guard the device itself.
    Guard(String, &'static str),
}

/// Where each access list applies, from configuration as IOS, NX-OS and
/// EOS write it: `ip access-group <acl> in|out`, `ipv6 traffic-filter`,
/// `ipv6 access-group`, `ip port access-group` and `mac access-group` under
/// an interface; `access-class` and `ipv6 access-class` under the terminal
/// lines; `ip access-group` under EOS's `management ssh` (or `telnet`,
/// `api …`) and `system control-plane`; and `ntp access-group <peer|serve|
/// serve-only|query-only> <acl>`, or EOS's `ntp serve ip access-group <acl>
/// in`, at the top. A row per list and place: the list, the interface (or
/// `vty 0 4`, `management ssh`, `control-plane`, `ntp`), the direction (for
/// NTP, the access it grants), its family, what it guards (`interface`,
/// `management`, `control-plane`, `ntp`) and the VRF it names. Read from
/// NX-OS `show running-config aclmgr` and `show running-config ntp`, and
/// from a `section` of the running configuration on IOS and EOS.
pub fn config_bindings(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut ctx = Context::None;
    let push = |out: &mut Vec<Value>,
                acl: &str,
                place: &str,
                dir: &str,
                family: &str,
                guards: &str,
                vrf: Option<&str>| {
        let mut row = json!({"access_list": acl, "interface": place, "direction": dir, "family": family, "applies_to": guards});
        if let Some(v) = vrf {
            row["vrf"] = json!(v);
        }
        out.push(row);
    };
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('!') {
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        if !line.starts_with(char::is_whitespace) {
            ctx = match (w[0], w.get(1).copied()) {
                ("interface", Some(name)) => Context::Interface(name.to_string()),
                ("line", Some("vty")) => Context::Guard(w[1..].join(" "), "management"),
                ("management", Some(_)) => Context::Guard(t.to_string(), "management"),
                ("system", Some("control-plane")) | ("control-plane", _) => {
                    Context::Guard("control-plane".into(), "control-plane")
                }
                _ => Context::None,
            };
            // `ntp access-group [ipv4|ipv6] peer <acl> [kod]` (IOS, NX-OS).
            if w.len() >= 4 && w[0] == "ntp" && w[1] == "access-group" {
                let (family, at) = match w[2] {
                    "ipv6" => ("ipv6", 3),
                    "ipv4" => ("ipv4", 3),
                    _ => ("ipv4", 2),
                };
                if let (Some(access), Some(acl)) = (w.get(at), w.get(at + 1)) {
                    if matches!(*access, "peer" | "serve" | "serve-only" | "query-only") {
                        push(&mut out, acl, "ntp", access, family, "ntp", None);
                    }
                }
            }
            // `ntp serve ip access-group <acl> [vrf <v>] in` (EOS).
            if w.len() >= 5 && w[0] == "ntp" && w[1] == "serve" && w[3] == "access-group" {
                let family = if w[2] == "ipv6" { "ipv6" } else { "ipv4" };
                push(
                    &mut out,
                    w[4],
                    "ntp",
                    "serve",
                    family,
                    "ntp",
                    vrf_of(&w[5..]),
                );
            }
            continue;
        }
        let (place, guards) = match &ctx {
            Context::None => continue,
            Context::Interface(n) => (n.as_str(), "interface"),
            Context::Guard(n, g) => (n.as_str(), *g),
        };
        // The keyword before the list's name, and the list's family.
        let (family, at) = match w.as_slice() {
            ["ip", "access-group", ..] | ["ip", "access-class", ..] => ("ipv4", 2),
            ["ip", "port", "access-group", ..] => ("ipv4", 3),
            ["ipv6", "traffic-filter", ..]
            | ["ipv6", "access-group", ..]
            | ["ipv6", "access-class", ..] => ("ipv6", 2),
            ["ipv6", "port", "traffic-filter", ..] => ("ipv6", 3),
            ["mac", "access-group", ..] => ("mac", 2),
            ["mac", "port", "access-group", ..] => ("mac", 3),
            ["access-class", ..] => ("ipv4", 1),
            _ => continue,
        };
        let Some(acl) = w.get(at) else { continue };
        let rest = &w[at + 1..];
        // A port access list on NX-OS applies inbound and says so only by its kind.
        let dir = rest
            .iter()
            .find(|x| matches!(**x, "in" | "out"))
            .copied()
            .unwrap_or("in");
        push(&mut out, acl, place, dir, family, guards, vrf_of(rest));
    }
    out
}

/// The VRF a binding names: `vrf <name>` among its words.
fn vrf_of<'a>(w: &[&'a str]) -> Option<&'a str> {
    w.iter()
        .position(|x| *x == "vrf")
        .and_then(|i| w.get(i + 1).copied())
}

/// IOS and IOS-XE `show ipv6 interface`: each interface's IPv6 access
/// lists, from the `Inbound access list <name>` and `Outgoing access list
/// <name>` lines its block carries when a traffic filter is applied. A
/// binding per list and direction; an interface with none has none.
/// Layout from the IPv6 command reference, not from a captured device.
pub fn ios_ipv6_interface_acls(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut iface: Option<String> = None;
    for line in raw.replace("\r\n", "\n").lines() {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with(char::is_whitespace) {
            iface = line.split_whitespace().next().map(str::to_string);
            continue;
        }
        let Some(name) = &iface else { continue };
        let t = line.trim();
        for (prefix, dir) in [
            ("Inbound access list", "in"),
            ("Outgoing access list", "out"),
        ] {
            let Some(rest) = t.strip_prefix(prefix) else {
                continue;
            };
            let rest = rest.trim();
            let rest = rest.strip_prefix("is ").unwrap_or(rest);
            let Some(acl) = rest
                .split_whitespace()
                .next()
                .map(|a| a.trim_end_matches(','))
            else {
                continue;
            };
            if acl.is_empty() || rest.starts_with("not set") {
                continue;
            }
            out.push(json!({"access_list": acl, "interface": name, "direction": dir, "family": "ipv6", "applies_to": "interface"}));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    //! Every fixture here is reconstructed from the vendor's documented
    //! layout, with invented names and addresses; none was captured.
    use super::*;
    use crate::tables::{normalise_all, Normalised};

    fn acl(rows: &[Value]) -> Vec<Normalised> {
        normalise_all(&["acl".to_string()], rows)
    }

    fn col(n: &Normalised, c: &str) -> String {
        n.columns.get(c).cloned().unwrap_or_default()
    }

    /// From the Nexus 9000 security configuration guide's `show
    /// access-lists` examples: IPv4 with per-entry statistics, IPv6, a MAC
    /// list, a remark, a wildcard, an address group and a port range.
    #[test]
    fn an_nx_os_rule_is_a_row_with_its_hits() {
        let raw = "
IP access list MGMT-SSH
        statistics per-entry
        5 remark management stations only
        10 permit tcp 10.255.32.0/24 any eq 22 [match=1482]
        20 permit tcp addrgroup JUMP-HOSTS any eq 22 [match=36]
        30 deny ip any any log [match=7]
IP access list LEGACY
        10 permit udp 10.1.0.0 0.0.255.255 range 1024 65535 192.0.2.10/32 eq 514
        20 permit tcp any gt 1023 any eq bgp
IPv6 access list MGMT-SSH-V6
        10 permit tcp 2001:DB8:FF::/64 any eq 22
MAC access list LLDP-ONLY
        10 permit any 0180.c200.000e 0000.0000.0000 0x88cc
";
        let n = acl(&nxos_access_lists(raw));
        assert_eq!(n.len(), 7, "the remark is no rule: {n:#?}");
        let r = |i: usize| {
            [
                "name", "type", "seq", "action", "proto", "src", "src_port", "dst", "dst_port",
                "hits",
            ]
            .map(|c| col(&n[i], c))
        };
        assert_eq!(
            r(0),
            [
                "MGMT-SSH",
                "ipv4",
                "10",
                "permit",
                "tcp",
                "10.255.32.0/24",
                "",
                "any",
                "eq 22",
                "1482"
            ]
        );
        assert_eq!(r(1)[5], "object-group JUMP-HOSTS");
        assert_eq!((r(2)[3].as_str(), r(2)[9].as_str()), ("deny", "7"));
        assert_eq!(n[2].extra.get("modifiers"), Some(&json!("log")));
        assert_eq!(
            r(3),
            [
                "LEGACY",
                "ipv4",
                "10",
                "permit",
                "udp",
                "10.1.0.0/16",
                "range 1024 65535",
                "192.0.2.10/32",
                "eq 514",
                ""
            ]
        );
        assert_eq!((r(4)[6].as_str(), r(4)[8].as_str()), ("gt 1023", "eq bgp"));
        assert_eq!(
            (r(5)[0].as_str(), r(5)[1].as_str(), r(5)[5].as_str()),
            ("MGMT-SSH-V6", "ipv6", "2001:db8:ff::/64")
        );
        assert_eq!(
            r(6)[..8],
            [
                "LLDP-ONLY",
                "mac",
                "10",
                "permit",
                "0x88cc",
                "any",
                "",
                "0180.c200.000e 0000.0000.0000"
            ]
        );
    }

    /// From the EOS manual's `show ip access-lists` example: a read-only
    /// system list with counters, several ports in one rule, a TTL test
    /// after the ports, the totals and interfaces under the list, and a
    /// standard list.
    #[test]
    fn an_eos_rule_is_a_row_with_its_hits_and_every_port() {
        let raw = "IP Access List default-control-plane-acl [readonly]
        counters per-entry
        10 permit icmp any any
        20 permit ip any any tracked [match 1725 packets, 0:00:00 ago]
        30 permit udp any any eq bfd ttl eq 255
        60 permit tcp any any eq ssh telnet www snmp bgp https msdp ldp netconf-ssh gnmi

        Total rules configured: 4
        Configured on Ingress: control-plane(default VRF)
        Active on     Ingress: control-plane(default VRF)

IP Access List MGMT
        counters per-entry
        10 permit tcp 10.255.0.0/16 any eq ssh [match 42 packets, 0:01:23 ago]
        20 deny ip any any log [match 3 packets, 1:00:00 ago]
Standard IP Access List SNMP-RO
        10 permit host 10.100.0.30
        20 deny any
IPV6 Access List MGMT6
        10 permit tcp 2001:db8:ff::/64 any eq ssh
";
        let rows = eos_access_lists(raw);
        let n = acl(&rows);
        assert_eq!(n.len(), 9, "{n:#?}");
        assert_eq!(
            (col(&n[1], "name").as_str(), col(&n[1], "hits").as_str()),
            ("default-control-plane-acl", "1725")
        );
        assert_eq!(n[1].extra.get("modifiers"), Some(&json!("tracked")));
        assert_eq!(
            (col(&n[2], "dst_port").as_str(), n[2].extra.get("modifiers")),
            ("eq bfd", Some(&json!("ttl eq 255")))
        );
        assert_eq!(
            col(&n[3], "dst_port"),
            "eq ssh telnet www snmp bgp https msdp ldp netconf-ssh gnmi"
        );
        assert_eq!(
            n[3].extra.get("modifiers"),
            None,
            "every port is a port: {:?}",
            n[3].extra
        );
        assert_eq!(
            ["name", "seq", "proto", "src", "dst", "dst_port", "hits"].map(|c| col(&n[4], c)),
            ["MGMT", "10", "tcp", "10.255.0.0/16", "any", "eq ssh", "42"]
        );
        assert_eq!(
            (col(&n[5], "action").as_str(), col(&n[5], "hits").as_str()),
            ("deny", "3")
        );
        assert_eq!(
            ["name", "proto", "src", "dst"].map(|c| col(&n[6], c)),
            ["SNMP-RO", "", "10.100.0.30/32", ""]
        );
        assert_eq!(rows[6]["standard"], json!(true));
        assert_eq!(col(&n[7], "src"), "any");
        assert_eq!(
            (col(&n[8], "type").as_str(), col(&n[8], "src").as_str()),
            ("ipv6", "2001:db8:ff::/64")
        );
    }

    /// EOS `show mac access-lists`, reconstructed from the EOS manual's
    /// MAC ACL examples, not captured: a list of MAC rules, one a host by
    /// its mask, with a hit count where the list keeps counters.
    #[test]
    fn an_eos_mac_list_is_rows_of_mac_rules() {
        let raw = "MAC Access List L2-IN
        counters per-entry
        10 deny 0200.0000.0001 0000.0000.0000 any [match 12 packets, 0:00:03 ago]
        20 permit any any
";
        let n = acl(&eos_access_lists(raw));
        assert_eq!(n.len(), 2, "{n:#?}");
        assert_eq!(
            ["name", "type", "seq", "action", "hits"].map(|c| col(&n[0], c)),
            ["L2-IN", "mac", "10", "deny", "12"]
        );
        assert_eq!(["src", "dst"].map(|c| col(&n[1], c)), ["any", "any"]);
    }

    /// The rest of EOS's documented `default-control-plane-acl`: a port
    /// list holds any name EOS knows a port by, not only the common ones;
    /// it ends where the other end or a modifier starts.
    #[test]
    fn an_eos_port_list_holds_every_port_name_until_the_next_end_or_a_modifier() {
        let raw = "IP Access List default-control-plane-acl [readonly]
        counters per-entry
        50 permit udp any any eq multihop-bfd micro-bfd sbfd
        60 permit udp any eq sbfd any eq sbfd-initiator
        90 permit udp any any eq bootps bootpc snmp rip ntp ldp ptp-event ptp-general
        100 permit tcp any any eq mlag ttl eq 255
        200 permit tcp any any eq nat ttl eq 255
        210 permit tcp any eq bgp any
        260 permit udp any any eq lsp-ping
        270 permit udp any eq lsp-ping any
        280 permit tcp any any eq ldap dhcp vxlan log
        290 permit tcp 10.0.0.0/8 neq 22 23 host 10.1.1.1 eq www established
        300 permit tcp any any gt 1023 tracked
";
        let n = acl(&eos_access_lists(raw));
        let got: Vec<[String; 3]> = n
            .iter()
            .map(|n| {
                [
                    col(n, "src_port"),
                    col(n, "dst_port"),
                    n.extra
                        .get("modifiers")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ]
            })
            .collect();
        let want: Vec<[&str; 3]> = vec![
            ["", "eq multihop-bfd micro-bfd sbfd", ""],
            ["eq sbfd", "eq sbfd-initiator", ""],
            [
                "",
                "eq bootps bootpc snmp rip ntp ldp ptp-event ptp-general",
                "",
            ],
            ["", "eq mlag", "ttl eq 255"],
            ["", "eq nat", "ttl eq 255"],
            ["eq bgp", "", ""],
            ["", "eq lsp-ping", ""],
            ["eq lsp-ping", "", ""],
            ["", "eq ldap dhcp vxlan", "log"],
            ["neq 22 23", "eq www", "established"],
            ["", "gt 1023", "tracked"],
        ];
        assert_eq!(
            got,
            want.iter().map(|r| r.map(String::from)).collect::<Vec<_>>()
        );
        assert_eq!(
            col(&n[9], "dst"),
            "10.1.1.1/32",
            "the source's ports end where the destination starts"
        );
    }

    fn bindings(rows: &[Value]) -> Vec<(String, String, String)> {
        normalise_all(&["fw_binding".to_string()], rows)
            .iter()
            .map(|n| (col(n, "policy"), col(n, "interface"), col(n, "direction")))
            .collect()
    }

    fn b(p: &str, i: &str, d: &str) -> (String, String, String) {
        (p.into(), i.into(), d.into())
    }

    /// An IOS running configuration's terminal lines and NTP, as the IOS
    /// configuration guides write them.
    #[test]
    fn the_lists_that_guard_the_terminal_lines_and_ntp_are_bindings() {
        let raw = "line vty 0 4
 exec-timeout 15 0
 access-class MGMT-SSH in vrf-also
 ipv6 access-class MGMT-SSH-V6 in
 transport input ssh
line vty 5 15
 access-class MGMT-SSH in
ntp access-group peer NTP-SERVERS
ntp access-group ipv4 serve-only NTP-CLIENTS kod
";
        let rows = config_bindings(raw);
        assert_eq!(
            bindings(&rows),
            vec![
                b("MGMT-SSH", "vty 0 4", "in"),
                b("MGMT-SSH-V6", "vty 0 4", "in"),
                b("MGMT-SSH", "vty 5 15", "in"),
                b("NTP-SERVERS", "ntp", "peer"),
                b("NTP-CLIENTS", "ntp", "serve-only")
            ]
        );
        assert_eq!(
            (rows[1]["family"].as_str(), rows[1]["applies_to"].as_str()),
            (Some("ipv6"), Some("management"))
        );
        assert_eq!(rows[3]["applies_to"], "ntp");
    }

    /// NX-OS `show running-config aclmgr`, from the Nexus security guide:
    /// the lists themselves are not bindings; a routed interface, a port
    /// list and the terminal lines are.
    #[test]
    fn nx_os_aclmgr_gives_interface_port_and_vty_bindings() {
        let raw = "!Command: show running-config aclmgr
!Running configuration last done at: Thu Oct 22 08:26:40 2026

version 10.3(4a) Bios:version 05.47
ip access-list MGMT-SSH
  statistics per-entry
  10 permit tcp 10.255.32.0/24 any eq 22
ip access-list USERS-IN
  10 deny tcp any any eq 445

interface Vlan200
  ip access-group USERS-IN in

interface Ethernet1/5
  ip port access-group USERS-IN in
  ipv6 traffic-filter USERS6-IN out

line vty
  access-class MGMT-SSH in
  ipv6 access-class MGMT-SSH-V6 in
";
        assert_eq!(
            bindings(&config_bindings(raw)),
            vec![
                b("USERS-IN", "Vlan200", "in"),
                b("USERS-IN", "Ethernet1/5", "in"),
                b("USERS6-IN", "Ethernet1/5", "out"),
                b("MGMT-SSH", "vty", "in"),
                b("MGMT-SSH-V6", "vty", "in")
            ]
        );
    }

    /// EOS configuration, from the EOS manual: an interface, SSH
    /// management in a VRF, the control plane and NTP's serve list.
    #[test]
    fn eos_management_control_plane_and_ntp_lists_are_bindings() {
        let raw = "interface Ethernet1
   description to core
   ip access-group EDGE-IN in
   ipv6 access-group EDGE6-IN in
!
interface Management1
   ip address 10.255.40.11/24
!
management ssh
   ip access-group MGMT-SSH vrf MGMT in
!
system control-plane
   ip access-group CP-PROTECT in
!
ntp serve ip access-group NTP-CLIENTS vrf MGMT in
ntp server vrf MGMT 10.255.40.250
";
        let rows = config_bindings(raw);
        assert_eq!(
            bindings(&rows),
            vec![
                b("EDGE-IN", "Ethernet1", "in"),
                b("EDGE6-IN", "Ethernet1", "in"),
                b("MGMT-SSH", "management ssh", "in"),
                b("CP-PROTECT", "control-plane", "in"),
                b("NTP-CLIENTS", "ntp", "serve")
            ]
        );
        assert_eq!(
            (rows[2]["vrf"].as_str(), rows[2]["applies_to"].as_str()),
            (Some("MGMT"), Some("management"))
        );
        assert_eq!(rows[4]["vrf"], "MGMT");
    }

    /// From the IOS IPv6 command reference's `show ipv6 interface`: a
    /// traffic filter each way on one interface, none on the other.
    #[test]
    fn an_ios_interface_s_ipv6_traffic_filters_are_bindings() {
        let raw = "GigabitEthernet0/0/0 is up, line protocol is up
  IPv6 is enabled, link-local address is FE80::1
  Global unicast address(es):
    2001:DB8:40::1, subnet is 2001:DB8:40::/64
  MTU is 1500 bytes
  Input features: Access List
  Inbound access list WAN6-IN
  Output features: Access List
  Outgoing access list WAN6-OUT
  ND DAD is enabled, number of DAD attempts: 1
GigabitEthernet0/0/1 is up, line protocol is up
  IPv6 is enabled, link-local address is FE80::2
  MTU is 1500 bytes
  Inbound access list is not set
";
        let rows = ios_ipv6_interface_acls(raw);
        assert_eq!(
            bindings(&rows),
            vec![
                b("WAN6-IN", "GigabitEthernet0/0/0", "in"),
                b("WAN6-OUT", "GigabitEthernet0/0/0", "out")
            ]
        );
        assert_eq!(rows[0]["family"], "ipv6");
        assert!(ios_ipv6_interface_acls("").is_empty());
    }
}
