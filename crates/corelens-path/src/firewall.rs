//! A firewall on the path: NAT and policy, in each vendor's order.
//!
//! - **FortiOS**: VIP (destination NAT) → route (policy routes, SD-WAN
//!   rules, then the table: `walk`) → policy → source NAT.
//! - **PAN-OS**: route on the pre-NAT destination (which decides the
//!   destination zone NAT is matched in) → NAT → policy (pre-NAT addresses,
//!   post-NAT zone) → route again on the translated destination.
//! - **ASA/FTD**: NAT before the route; the access policy sees real addresses.
//! - **Anything else with policy rows**: route → policy → source NAT.
//!
//! Matching is three-valued. A rule that names an address or service object
//! the tables do not resolve is neither a match nor a miss: the verdict is
//! then undetermined, naming the object — never a guessed allow.

use std::net::IpAddr;

use corelens_topology::ifname::key;
use serde::Serialize;

use crate::model::{Box_, FwPolicy, NatRule, Prefix};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Forti,
    Pan,
    Asa,
    Other,
}

pub fn kind(b: &Box_) -> Option<Kind> {
    match b.os.as_deref() {
        Some("fortios") => Some(Kind::Forti),
        Some("panos") => Some(Kind::Pan),
        // An FTD whose rules came from its FMC is zone-based.
        Some("cisco_asa") | Some("cisco_ftd") if b.policy_from.as_deref() == Some("fmc") => {
            Some(Kind::Other)
        }
        Some("cisco_asa") | Some("cisco_ftd") => Some(Kind::Asa),
        _ if !b.fw.is_empty() || b.role.as_deref() == Some("firewall") => Some(Kind::Other),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Tri {
    Yes,
    No,
    Unknown(String),
}

impl Tri {
    /// Both must hold: a miss anywhere is a miss; otherwise the first unknown.
    pub fn and(self, other: Tri) -> Tri {
        match (self, other) {
            (Tri::No, _) | (_, Tri::No) => Tri::No,
            (Tri::Unknown(a), _) => Tri::Unknown(a),
            (_, Tri::Unknown(b)) => Tri::Unknown(b),
            _ => Tri::Yes,
        }
    }
}

/// A word every vendor uses for every address or every service.
pub fn is_any(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "any" | "all" | "any4" | "0.0.0.0/0" | "0.0.0.0 0.0.0.0" | "*" | "any-ipv4"
    )
}

/// A MAC as twelve lower-case hex digits.
fn mac_hex(m: &str) -> String {
    m.chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Whether `src` is the MAC `item` or inside its `from-to` range.
fn mac_in(src: &str, item: &str) -> bool {
    let src = mac_hex(src);
    match item.split_once('-') {
        Some((a, z)) => {
            let n = |x: &str| u64::from_str_radix(&mac_hex(x), 16).ok();
            matches!((n(&src), n(a), n(z)), (Some(s), Some(a), Some(z)) if a <= s && s <= z)
        }
        None => mac_hex(item) == src,
    }
}

/// Not routable on the internet, so in no internet-service entry: RFC 1918,
/// shared (100.64/10), loopback, link-local, the documentation ranges
/// (RFC 5737); IPv6 unique-local, link-local and documentation (2001:db8::/32).
fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
                || matches!(
                    (o[0], o[1], o[2]),
                    (192, 0, 2) | (198, 51, 100) | (203, 0, 113)
                )
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            a.is_loopback()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0] == 0x2001 && s[1] == 0x0db8)
        }
    }
}

/// One address item: `any`, an address, a prefix (`/24` or a mask), `host
/// a.b.c.d`, a range `a-b`. `None` when it is a name the tables do not define.
fn addr_item(item: &str, ip: IpAddr) -> Option<bool> {
    let t = item.trim();
    if is_any(t) {
        return Some(true);
    }
    // FortiGuard's internet-service entries are public ranges; a
    // private address is in none of them, a public one cannot be told.
    if t.starts_with("isdb:") {
        return if is_private(ip) { Some(false) } else { None };
    }
    let t = t.strip_prefix("host ").unwrap_or(t).trim();
    if let Some((a, z)) = t.split_once('-') {
        if let (Ok(a), Ok(z)) = (a.trim().parse::<IpAddr>(), z.trim().parse::<IpAddr>()) {
            return Some(crate::model::in_range(ip, a, z));
        }
    }
    Prefix::parse(t).map(|n| n.contains(ip))
}

/// A rule's address list against an address. `names` are objects known to
/// stand for this address here — a FortiOS VIP applied on arrival is written
/// by its name in the policy that allows it.
pub fn addr_match(list: &[String], ip: IpAddr, names: &[String]) -> Tri {
    if list.is_empty() {
        return Tri::Yes;
    }
    let mut unknown = None;
    for item in list {
        if names.iter().any(|n| n.eq_ignore_ascii_case(item.trim())) {
            return Tri::Yes;
        }
        // A MAC or MAC range, against the source's MAC when it is known.
        if let Some(m) = item.trim().strip_prefix("mac:") {
            match names.iter().find_map(|n| n.strip_prefix("mac:")) {
                Some(src) if mac_in(src, m) => return Tri::Yes,
                Some(_) => {}
                None => {
                    unknown.get_or_insert_with(|| format!("mac:{m}"));
                }
            }
            continue;
        }
        match addr_item(item, ip) {
            Some(true) => return Tri::Yes,
            Some(false) => {}
            None => {
                unknown.get_or_insert_with(|| item.trim().to_string());
            }
        }
    }
    match unknown {
        Some(name) if name.starts_with("mac:") => Tri::Unknown(format!("the rule names the MAC {}, and the firewall's ARP has no MAC for {ip}", &name[4..])),
        Some(name) if name.starts_with("isdb:") => Tri::Unknown(format!("the internet-service entry \"{}\" is FortiGuard's, and its addresses are not collected", &name[5..])),
        Some(name) => Tri::Unknown(format!("the address object \"{name}\" is not in the collected tables")),
        None => Tri::No,
    }
}

/// Services a vendor predefines, by the name its policies use (FortiOS,
/// PAN-OS and ASA defaults — the vendor's definitions, not a guess).
///
/// A name means what the vendor whose policy holds it made it mean, and
/// vendors disagree: FortiOS's `HTTP` is TCP 80 where 80 and 8080 is
/// PAN-OS's `service-http`, its `SMB` is 445 and `SAMBA` 139, its `SNMP`
/// is TCP as well as UDP. One table for all said a FortiGate's policy on
/// HTTP allowed 8080.
pub fn predefined(kind: Kind, name: &str) -> Option<&'static [(u8, u16, u16)]> {
    const TCP: u8 = 6;
    const UDP: u8 = 17;
    const ICMP: u8 = 1;
    let name = name.to_ascii_lowercase();
    if kind == Kind::Forti {
        match name.as_str() {
            "smb" => return Some(&[(TCP, 445, 445)]),
            "samba" => return Some(&[(TCP, 139, 139)]),
            "snmp" => return Some(&[(TCP, 161, 162), (UDP, 161, 162)]),
            "kerberos" => {
                return Some(&[
                    (TCP, 88, 88),
                    (UDP, 88, 88),
                    (TCP, 464, 464),
                    (UDP, 464, 464),
                ])
            }
            _ => {}
        }
    }
    Some(match name.as_str() {
        "all_tcp" => &[(TCP, 1, 65535)],
        "all_udp" => &[(UDP, 1, 65535)],
        "all_icmp" | "ping" | "icmp" | "echo" => &[(ICMP, 0, 0)],
        "http" | "www" => &[(TCP, 80, 80)],
        // PAN-OS's own name, which is both.
        "service-http" => &[(TCP, 80, 80), (TCP, 8080, 8080)],
        "https" | "service-https" => &[(TCP, 443, 443)],
        // FortiOS's predefined QUIC.
        "quic" => &[(UDP, 443, 443)],
        "ssh" => &[(TCP, 22, 22)],
        "telnet" => &[(TCP, 23, 23)],
        "dns" | "domain" => &[(TCP, 53, 53), (UDP, 53, 53)],
        "ntp" => &[(UDP, 123, 123), (TCP, 123, 123)],
        "smtp" => &[(TCP, 25, 25)],
        "smtps" => &[(TCP, 465, 465)],
        "imap" => &[(TCP, 143, 143)],
        "imaps" => &[(TCP, 993, 993)],
        "pop3" => &[(TCP, 110, 110)],
        "pop3s" => &[(TCP, 995, 995)],
        "ftp" => &[(TCP, 21, 21)],
        "rdp" => &[(TCP, 3389, 3389)],
        "snmp" => &[(UDP, 161, 162)],
        "syslog" => &[(UDP, 514, 514)],
        "ldap" => &[(TCP, 389, 389)],
        "kerberos" => &[(TCP, 88, 88), (UDP, 88, 88)],
        "smb" | "samba" => &[(TCP, 139, 139), (TCP, 445, 445)],
        "mysql" => &[(TCP, 3306, 3306)],
        "ms-sql" => &[(TCP, 1433, 1434)],
        _ => return None,
    })
}

/// A protocol name or number.
pub fn proto_number(p: &str) -> Option<u8> {
    match p.trim().to_ascii_lowercase().as_str() {
        "tcp" => Some(6),
        "udp" => Some(17),
        "icmp" => Some(1),
        n => n.parse().ok(),
    }
}

/// `tcp/443`, `tcp_443`, `TCP-443`, `udp:53`, `tcp/1000-2000`, `443`.
pub fn port_form(s: &str) -> Option<(Option<u8>, u16, u16)> {
    let t = s.trim().to_ascii_lowercase();
    let (proto, rest) = match t.find(['/', '_', ':', '-']) {
        Some(i)
            if t[..i].chars().all(|c| c.is_ascii_alphabetic())
                && !t[..i].is_empty()
                && proto_number(&t[..i]).is_some() =>
        {
            (proto_number(&t[..i]), &t[i + 1..])
        }
        _ => (None, t.as_str()),
    };
    let rest = rest.trim();
    let port = |p: &str| port_number(p.trim());
    // `lt 1024`, `gt 1023`: the ASA's open-ended forms.
    if let Some(p) = rest.strip_prefix("lt ") {
        return Some((proto, 1, port(p)?.checked_sub(1)?));
    }
    if let Some(p) = rest.strip_prefix("gt ") {
        return Some((proto, port(p)?.checked_add(1)?, 65535));
    }
    // A name with a dash in it (`ftp-data`) before a range of two.
    if let Some(p) = port(rest) {
        return Some((proto, p, p));
    }
    let (a, z) = rest.split_once('-')?;
    Some((proto, port(a)?, port(z)?))
}

/// A port by number, or by the name ASA configurations write
/// (its command reference's TCP and UDP port literals). The same table as
/// `corelens-collect`'s ASA reader; a test holds the two together.
pub fn port_number(name: &str) -> Option<u16> {
    if let Ok(n) = name.parse() {
        return Some(n);
    }
    Some(match name {
        "aol" => 5190,
        "bgp" => 179,
        "chargen" => 19,
        "citrix-ica" => 1494,
        "ctiqbe" => 2748,
        "daytime" => 13,
        "discard" => 9,
        "domain" => 53,
        "echo" => 7,
        "exec" => 512,
        "finger" => 79,
        "ftp" => 21,
        "ftp-data" => 20,
        "gopher" => 70,
        "h323" => 1720,
        "hostname" => 101,
        "http" | "www" => 80,
        "https" => 443,
        "ident" => 113,
        "imap4" => 143,
        "irc" => 194,
        "kerberos" => 750,
        "klogin" => 543,
        "kshell" => 544,
        "ldap" => 389,
        "ldaps" => 636,
        "login" => 513,
        "lotusnotes" => 1352,
        "lpd" => 515,
        "netbios-ssn" => 139,
        "nfs" => 2049,
        "nntp" => 119,
        "pop2" => 109,
        "pop3" => 110,
        "pptp" => 1723,
        "rsh" | "cmd" => 514,
        "rtsp" => 554,
        "sip" => 5060,
        "smtp" => 25,
        "sqlnet" => 1521,
        "ssh" => 22,
        "sunrpc" => 111,
        "tacacs" => 49,
        "talk" => 517,
        "telnet" => 23,
        "uucp" => 540,
        "whois" => 43,
        "biff" => 512,
        "bootpc" => 68,
        "bootps" => 67,
        "isakmp" => 500,
        "nameserver" => 42,
        "netbios-dgm" => 138,
        "netbios-ns" => 137,
        "ntp" => 123,
        "radius" => 1645,
        "radius-acct" => 1646,
        "rip" => 520,
        "snmp" => 161,
        "snmptrap" => 162,
        "syslog" => 514,
        "tftp" => 69,
        "vxlan" => 4789,
        "xdmcp" => 177,
        _ => return None,
    })
}

pub fn svc_match(list: &[String], proto: Option<u8>, port: Option<u16>) -> Tri {
    svc_match_on(Kind::Other, list, proto, port)
}

/// `svc_match` for a device of a known kind, whose predefined names are
/// read as that vendor defines them. A service that also names a source
/// port is not known to match, as no source port is given.
pub fn svc_match_on(kind: Kind, list: &[String], proto: Option<u8>, port: Option<u16>) -> Tri {
    svc_match_ports(kind, list, proto, port, None)
}

/// A service item and the source-port condition after it, if any:
/// `tcp/443 source eq 5000` → (`tcp/443`, `eq 5000`).
pub fn split_source(item: &str) -> (&str, Option<&str>) {
    let t = item.trim();
    match t.to_ascii_lowercase().find(" source ") {
        Some(i) => (t[..i].trim(), Some(t[i + " source ".len()..].trim())),
        None => match t.to_ascii_lowercase().strip_prefix("source ") {
            Some(_) => ("any", Some(t["source ".len()..].trim())),
            None => (t, None),
        },
    }
}

/// A source-port condition as the port ranges it allows: an ASA's `eq`,
/// `lt`, `gt`, `neq` and `range a b`, or a port, a range and a list of
/// them (`514`, `1024-65535`, `80,443`). `None` if it cannot be read.
pub fn source_ranges(spec: &str) -> Option<Vec<(u16, u16)>> {
    let t = spec.trim().to_ascii_lowercase();
    let words: Vec<&str> = t.split_whitespace().collect();
    let p = |w: &str| port_number(w.trim());
    Some(match words[..] {
        ["eq", a] => vec![(p(a)?, p(a)?)],
        ["lt", a] => vec![(0, p(a)?.checked_sub(1)?)],
        ["gt", a] => vec![(p(a)?.checked_add(1)?, 65535)],
        ["neq", a] => {
            let n = p(a)?;
            let mut v = Vec::new();
            if n > 0 {
                v.push((0, n - 1));
            }
            if n < 65535 {
                v.push((n + 1, 65535));
            }
            v
        }
        ["range", a, z] => vec![(p(a)?, p(z)?)],
        _ => {
            let mut v = Vec::new();
            for part in t.split(',').map(str::trim).filter(|x| !x.is_empty()) {
                v.push(match p(part) {
                    Some(n) => (n, n),
                    None => {
                        let (a, z) = part.split_once('-')?;
                        (p(a)?, p(z)?)
                    }
                });
            }
            if v.is_empty() {
                return None;
            }
            v
        }
    })
}

/// A flow's source port against a source-port condition.
fn source_match(spec: &str, src_port: Option<u16>) -> Tri {
    let Some(ranges) = source_ranges(spec) else {
        return Tri::Unknown(format!("the source port \"{spec}\" could not be read"));
    };
    match src_port {
        Some(sp) if ranges.iter().any(|(a, z)| *a <= sp && sp <= *z) => Tri::Yes,
        Some(_) => Tri::No,
        None => Tri::Unknown(format!(
            "the flow's source port was not given, and the rule allows only source port {spec}"
        )),
    }
}

/// `svc_match_on` with the flow's source port: a service item that also
/// names a source port (`udp/514 source eq 514`) matches only a flow
/// from one of those ports.
pub fn svc_match_ports(
    kind: Kind,
    list: &[String],
    proto: Option<u8>,
    port: Option<u16>,
    src_port: Option<u16>,
) -> Tri {
    if list.is_empty() {
        return Tri::Yes;
    }
    let mut unknown = None;
    for item in list {
        let (t, source) = split_source(item);
        if let Some(spec) = source {
            match svc_match_on(kind, &[t.to_string()], proto, port)
                .and(source_match(spec, src_port))
            {
                Tri::Yes => return Tri::Yes,
                Tri::No => {}
                Tri::Unknown(u) => {
                    unknown.get_or_insert(u);
                }
            }
            continue;
        }
        if is_any(t) || t.eq_ignore_ascii_case("ip") || t.eq_ignore_ascii_case("ALL") {
            return Tri::Yes;
        }
        let ranges: Vec<(Option<u8>, u16, u16)> = match predefined(kind, t) {
            Some(r) => r.iter().map(|(p, a, z)| (Some(*p), *a, *z)).collect(),
            None => match port_form(t) {
                Some(r) => vec![r],
                None => {
                    if let (Some(p), Some(want)) = (proto_number(t), proto) {
                        // A bare protocol: `tcp`, `udp`, `icmp`.
                        if t.chars().all(|c| c.is_ascii_alphabetic()) {
                            if p == want {
                                return Tri::Yes;
                            }
                            continue;
                        }
                    }
                    unknown.get_or_insert_with(|| {
                        format!("the service \"{t}\" is not in the collected tables")
                    });
                    continue;
                }
            },
        };
        for (p, a, z) in ranges {
            match (proto, port) {
                (Some(want), _) if p.is_some() && p != Some(want) => {}
                (_, _) if p == Some(1) => {
                    if proto == Some(1) {
                        return Tri::Yes;
                    }
                    if proto.is_none() {
                        unknown.get_or_insert_with(|| {
                            format!(
                                "the flow's protocol was not given, and the rule allows only {t}"
                            )
                        });
                    }
                }
                (_, Some(port)) if a <= port && port <= z => {
                    if proto.is_some() || p.is_none() {
                        return Tri::Yes;
                    }
                    unknown.get_or_insert_with(|| {
                        format!("the flow's protocol was not given, and the rule allows only {t}")
                    });
                }
                (_, Some(_)) => {}
                (_, None) => {
                    unknown.get_or_insert_with(|| {
                        format!("the flow's port was not given, and the rule allows only {t}")
                    });
                }
            }
        }
    }
    match unknown {
        Some(u) => Tri::Unknown(u),
        None => Tri::No,
    }
}

/// A rule's own source ports (an FMC rule's `sourcePorts`) against the
/// flow's: none listed is any. Each item's protocol is matched even where
/// the flow's source port was not given, so a flow of another protocol
/// is not stopped by them, and an item that names only a protocol matches
/// any source port of it.
pub fn src_svc_match(kind: Kind, list: &[String], proto: Option<u8>, src_port: Option<u16>) -> Tri {
    if list.is_empty() || list.iter().any(|s| is_any(s)) {
        return Tri::Yes;
    }
    match svc_match_ports(kind, list, proto, src_port, None) {
        Tri::Unknown(_)
            if src_port.is_none()
                && proto.is_some()
                && list.iter().all(|s| svc_readable(kind, s)) =>
        {
            Tri::Unknown(format!(
                "the flow's source port was not given, and the rule allows only source port {}",
                list.join(", ")
            ))
        }
        t => t,
    }
}

/// Whether a service item is one `svc_match_ports` can read without the
/// collected tables: a predefined name, a `proto/port` form or a bare
/// protocol.
fn svc_readable(kind: Kind, item: &str) -> bool {
    let t = split_source(item).0;
    is_any(t)
        || predefined(kind, t).is_some()
        || port_form(t).is_some()
        || (proto_number(t).is_some() && t.chars().all(|c| c.is_ascii_alphabetic()))
}

fn zone_match(list: &[String], candidates: &[String]) -> Tri {
    zone_match_on(None, list, candidates)
}

/// A zone the box's tables cannot place is not a miss. A name that
/// is one of the box's own interfaces, or a zone it defines, decides; a
/// zone it never defined — PAN-OS policies collected without the zone
/// table — is unknown, and an empty candidate list (no arriving
/// interface) is unknown too.
fn zone_match_on(b: Option<&Box_>, list: &[String], candidates: &[String]) -> Tri {
    if list.is_empty() || list.iter().any(|z| is_any(z)) {
        return Tri::Yes;
    }
    if candidates.is_empty() {
        return Tri::Unknown("the interface the packet arrives or leaves on is not known".into());
    }
    let want: Vec<String> = candidates.iter().map(|c| key(c)).collect();
    if list.iter().any(|z| want.contains(&key(z))) {
        return Tri::Yes;
    }
    if let Some(b) = b {
        let placed = |z: &String| {
            b.zones.contains_key(z)
                || b.zones.keys().any(|k| key(k) == key(z))
                || b.ifaces.contains(&key(z))
                || b.addrs
                    .iter()
                    .any(|a| a.iface.as_deref().map(key) == Some(key(z)))
        };
        if let Some(z) = list.iter().find(|z| !placed(z)) {
            return Tri::Unknown(format!("the zone \"{z}\" is not in the collected tables"));
        }
    }
    Tri::No
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Allow,
    Deny,
    Undetermined,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FwVerdict {
    pub zone_in: Option<String>,
    pub zone_out: Option<String>,
    /// The policy that decided, as the device names it.
    pub policy: Option<String>,
    pub action: Option<String>,
    pub verdict: Verdict,
    /// In one sentence, why.
    pub reason: String,
    /// The steps whose replies the decision rests on: the rule's, then
    /// those that defined the objects it named. Empty for a default.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
}

fn allows(action: &str) -> bool {
    matches!(
        action.trim().to_ascii_lowercase().as_str(),
        "allow" | "accept" | "permit" | "pass" | "trust"
    )
}

/// The flow a policy is asked about.
pub struct Flow<'a> {
    pub zones_in: &'a [String],
    pub zones_out: &'a [String],
    pub src: IpAddr,
    pub dst: IpAddr,
    pub proto: Option<u8>,
    pub port: Option<u16>,
    /// The flow's source port, where it was given.
    pub src_port: Option<u16>,
    /// Objects that stand for the destination here (an applied VIP).
    pub dst_names: &'a [String],
}

fn first_named_zone(b: &Box_, zones: &[String]) -> Option<String> {
    // The zone the device defines, else the interface itself.
    zones
        .iter()
        .find(|z| b.zones.contains_key(*z))
        .or_else(|| zones.last())
        .cloned()
}

/// The first enabled policy that matches decides; none that matches is the
/// vendor's default.
pub fn verdict(b: &Box_, k: Kind, flow: &Flow) -> FwVerdict {
    turned_round(b, flow, by_policy(b, k, flow))
}

/// A packet that leaves by the interface it came in by. A FortiGate with
/// `allow-traffic-redirect` on sends it back with no policy asked, and
/// whether that is on by default depends on the release (off from 7.4.10
/// and 7.6.5, on before); an ASA drops it, whatever its access lists say,
/// unless `same-security-traffic permit intra-interface` is set. Neither
/// setting is collected, so the policy alone does not decide.
fn turned_round(b: &Box_, flow: &Flow, mut out: FwVerdict) -> FwVerdict {
    let (Some(i), Some(o)) = (flow.zones_in.last(), flow.zones_out.last()) else {
        return out;
    };
    if key(i) != key(o) {
        return out;
    }
    let (word, more) = match (b.os.as_deref(), out.verdict) {
        (Some("fortios"), Verdict::Deny) => (
            "FortiOS lets it back out with no policy asked where `allow-traffic-redirect` is on",
            "applies only where it is off",
        ),
        (Some("cisco_asa"), Verdict::Allow) => (
            "an ASA does that only with `same-security-traffic permit intra-interface`",
            "counts only then",
        ),
        _ => return out,
    };
    let policy = out.policy.clone().unwrap_or_else(|| "the policy".into());
    out.verdict = Verdict::Undetermined;
    out.reason = format!("It leaves by {o}, the interface it came in by: {word}, and {policy} {more}. The setting was not collected.");
    out
}

fn by_policy(b: &Box_, k: Kind, flow: &Flow) -> FwVerdict {
    let zone_in = first_named_zone(b, flow.zones_in);
    let zone_out = first_named_zone(b, flow.zones_out);
    let mut out = FwVerdict {
        zone_in: zone_in.clone(),
        zone_out: zone_out.clone(),
        policy: None,
        action: None,
        verdict: Verdict::Undetermined,
        reason: String::new(),
        commands: Vec::new(),
    };
    if !b.has_table("fw_policy") {
        out.reason = format!("No firewall policy was collected from {}, so what it does with this flow is not known.", b.name);
        return out;
    }
    if k == Kind::Asa && b.has_table("fw_binding") {
        return asa_verdict(b, flow, out);
    }
    // A trace that starts at the firewall is its own traffic, which
    // its forward policy does not govern; what does is not collected.
    if flow.zones_in.is_empty() {
        out.reason = format!("The traffic is {}'s own; a firewall's forward policy does not apply to its own traffic, and what does is not collected.", b.name);
        return out;
    }
    // The source's MAC, as this firewall's ARP has it, for MAC objects.
    let src_names: Vec<String> = b
        .arp_for(flow.src)
        .map(|a| vec![format!("mac:{}", mac_hex(&a.mac))])
        .unwrap_or_default();
    for p in b.fw.iter().filter(|p| p.enabled) {
        // An ASA access list applies where `access-group` binds it. A rule
        // with no interface recorded could apply to either direction.
        let bound_here = if k == Kind::Asa && p.src_zones.is_empty() && p.dst_zones.is_empty() {
            Tri::Unknown(format!(
                "the interface {} is bound to was not collected",
                p.label()
            ))
        } else {
            Tri::Yes
        };
        let m = bound_here
            .and(zone_match_on(Some(b), &p.src_zones, flow.zones_in))
            .and(zone_match_on(Some(b), &p.dst_zones, flow.zones_out))
            .and(addr_match(&p.src_addr, flow.src, &src_names))
            .and(addr_match(&p.dst_addr, flow.dst, flow.dst_names))
            .and(svc_match_ports(
                k,
                &p.services,
                flow.proto,
                flow.port,
                flow.src_port,
            ))
            .and(src_svc_match(k, &p.src_services, flow.proto, flow.src_port));
        match m {
            Tri::No => continue,
            Tri::Yes => return decided(out, p),
            Tri::Unknown(why) => {
                out.policy = Some(p.label());
                out.action = Some(p.action.clone());
                out.reason = format!(
                    "{} would decide if it matches, and whether it does is not known: {why}.",
                    p.label()
                );
                out.commands = rests_on(p);
                return out;
            }
        }
    }
    // Nothing matched: the vendor's default.
    let (verdict, policy, reason) = match k {
        Kind::Pan if zone_in.is_some() && zone_in == zone_out => (
            Verdict::Allow,
            "intrazone-default",
            "No rule matched; PAN-OS allows traffic within one zone by default.",
        ),
        Kind::Pan => (
            Verdict::Deny,
            "interzone-default",
            "No rule matched; PAN-OS denies traffic between zones by default.",
        ),
        Kind::Forti => (
            Verdict::Deny,
            "implicit deny (policy 0)",
            "No policy matched; FortiOS denies what no policy allows.",
        ),
        _ => (
            Verdict::Deny,
            "implicit deny",
            "No rule matched; what no rule allows is denied.",
        ),
    };
    out.verdict = verdict;
    out.policy = Some(policy.into());
    out.reason = reason.into();
    out
}

/// One access list's first matching line: `Some` with the verdict when a
/// line decides (or cannot be decided), `None` when no line matches.
fn acl_first_match(b: &Box_, acl: &str, flow: &Flow, out: &FwVerdict) -> Option<FwVerdict> {
    for p in
        b.fw.iter()
            .filter(|p| p.enabled && p.name.as_deref() == Some(acl))
    {
        let m = addr_match(&p.src_addr, flow.src, &[])
            .and(addr_match(&p.dst_addr, flow.dst, flow.dst_names))
            .and(svc_match_ports(
                Kind::Asa,
                &p.services,
                flow.proto,
                flow.port,
                flow.src_port,
            ))
            .and(src_svc_match(
                Kind::Asa,
                &p.src_services,
                flow.proto,
                flow.src_port,
            ));
        match m {
            Tri::No => continue,
            Tri::Yes => return Some(decided(out.clone(), p)),
            Tri::Unknown(why) => {
                let mut o = out.clone();
                o.policy = Some(p.label());
                o.action = Some(p.action.clone());
                o.reason = format!(
                    "{} would decide if it matches, and whether it does is not known: {why}.",
                    p.label()
                );
                o.commands = rests_on(p);
                return Some(o);
            }
        }
    }
    None
}

fn bound(b: &Box_, direction: &str, zones: &[String]) -> Option<String> {
    let want: Vec<String> = zones.iter().map(|z| key(z)).collect();
    b.bindings
        .iter()
        .find(|x| {
            x.direction == direction
                && x.interface
                    .as_deref()
                    .map(|i| want.contains(&key(i)))
                    .unwrap_or(false)
        })
        .map(|x| x.policy.clone())
}

/// An ASA with its `access-group` lines, in the order the ASA
/// applies them: the list bound inbound on the arriving interface, then a
/// global list, then the implicit deny — or, with no list at all, the
/// security levels; then the list bound outbound on the leaving interface.
fn asa_verdict(b: &Box_, flow: &Flow, out: FwVerdict) -> FwVerdict {
    let inbound = bound(b, "in", flow.zones_in);
    let global = b
        .bindings
        .iter()
        .find(|x| x.direction == "global")
        .map(|x| x.policy.clone());
    let mut passed: Option<FwVerdict> = None;
    for acl in inbound.iter().chain(global.iter()) {
        if let Some(v) = acl_first_match(b, acl, flow, &out) {
            if v.verdict != Verdict::Allow {
                return v;
            }
            passed = Some(v);
            break;
        }
    }
    let passed = match passed {
        Some(v) => v,
        None if inbound.is_some() || global.is_some() => {
            let names: Vec<String> = inbound.iter().chain(global.iter()).cloned().collect();
            let mut o = out.clone();
            o.verdict = Verdict::Deny;
            o.policy = Some("implicit deny".into());
            o.reason = format!(
                "No line of {} matches, and an access list ends in an implicit deny.",
                names.join(" or ")
            );
            return o;
        }
        None => {
            // No list on the way in: the ASA compares security levels.
            let level = |z: &Option<String>| z.as_ref().and_then(|z| b.security.get(z)).copied();
            let mut o = out.clone();
            match (level(&out.zone_in), level(&out.zone_out)) {
                (Some(a), Some(z)) if a > z => {
                    o.verdict = Verdict::Allow;
                    o.policy = Some("security level".into());
                    o.reason = format!("No access list is bound inbound on {}; its security level {a} is higher than {}'s {z}, which the ASA allows.", out.zone_in.clone().unwrap_or_default(), out.zone_out.clone().unwrap_or_default());
                    o
                }
                (Some(a), Some(z)) if a < z => {
                    o.verdict = Verdict::Deny;
                    o.policy = Some("security level".into());
                    o.reason = format!("No access list is bound inbound on {}; its security level {a} is lower than {}'s {z}, which the ASA denies.", out.zone_in.clone().unwrap_or_default(), out.zone_out.clone().unwrap_or_default());
                    return o;
                }
                (Some(a), Some(_)) => {
                    o.reason = format!("No access list is bound inbound, and both interfaces are at security level {a}; whether `same-security-traffic permit` is set was not collected.");
                    return o;
                }
                _ => {
                    o.reason = "No access list is bound inbound, and the interfaces' security levels (`show nameif`) were not collected.".into();
                    return o;
                }
            }
        }
    };
    if let Some(acl) = bound(b, "out", flow.zones_out) {
        return match acl_first_match(b, &acl, flow, &out) {
            Some(v) if v.verdict == Verdict::Allow => {
                let mut v2 = v;
                v2.reason = format!("{} Then {}", passed.reason, v2.reason);
                v2
            }
            Some(v) => v,
            None => {
                let mut o = out.clone();
                o.verdict = Verdict::Deny;
                o.policy = Some("implicit deny".into());
                o.reason = format!(
                    "{} Then no line of {acl}, bound outbound, matches: implicit deny.",
                    passed.reason
                );
                o
            }
        };
    }
    passed
}

fn decided(mut out: FwVerdict, p: &FwPolicy) -> FwVerdict {
    out.policy = Some(p.label());
    out.action = Some(p.action.clone());
    out.verdict = if allows(&p.action) {
        Verdict::Allow
    } else {
        Verdict::Deny
    };
    out.reason = format!(
        "{} is the first enabled rule that matches, and it says {}.",
        p.label(),
        if p.action.is_empty() {
            "nothing"
        } else {
            &p.action
        }
    );
    out.commands = rests_on(p);
    out
}

/// The steps a rule's decision rests on: its own, then its objects'.
fn rests_on(p: &FwPolicy) -> Vec<String> {
    std::iter::once(&p.command)
        .chain(&p.object_commands)
        .filter(|c| !c.is_empty())
        .cloned()
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rewrite {
    pub rule: String,
    pub kind: String,
    /// `source` or `destination`.
    pub field: String,
    pub was: String,
    pub now: String,
}

fn nat_kind_is_dst(r: &NatRule) -> bool {
    let k = &r.kind;
    k.contains("vip")
        || k.contains("dnat")
        || k.contains("destination")
        || k.contains("port-forward")
        || (r.trans_dst.is_some() && r.orig_dst.is_some())
}

fn nat_kind_is_src(r: &NatRule) -> bool {
    let k = &r.kind;
    k.contains("snat")
        || k.contains("source")
        || k.contains("dynamic")
        || k.contains("hide")
        || k.contains("masquerade")
        || k.contains("pat")
        || (r.trans_src.is_some() && r.orig_src.is_some())
}

/// One address a translation writes: a single address (or a one-address range).
fn single(s: &str) -> Option<IpAddr> {
    let t = s.trim();
    if let Some((a, z)) = t.split_once('-') {
        let (a, z) = (
            a.trim().parse::<IpAddr>().ok()?,
            z.trim().parse::<IpAddr>().ok()?,
        );
        return (a == z).then_some(a);
    }
    let n = Prefix::parse(t)?;
    n.is_host().then(|| n.ip())
}

fn zone_ok(field: &Option<String>, zones: &[String]) -> Tri {
    match field {
        None => Tri::Yes,
        Some(z) => zone_match(
            &z.split([',', ';'])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>(),
            zones,
        ),
    }
}

fn list(s: &Option<String>) -> Vec<String> {
    s.as_deref()
        .map(|v| {
            v.split([',', ';'])
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// An ASA's or FTD's rule for one source towards one destination, both
/// fixed (`source static A B destination static C D`): A is B and D is C to
/// the far side, and the rule is read from either side. The same rule with
/// each its own is how a flow is kept out of the rules after it.
fn asa_twice_static(b: &Box_, r: &NatRule) -> bool {
    matches!(b.os.as_deref(), Some("cisco_asa") | Some("cisco_ftd"))
        && r.kind.contains("static")
        && r.orig_src.is_some()
        && r.orig_dst.is_some()
}

/// Whether a rule writes back what it matched: each address stays itself.
fn unchanged(orig: &str, trans: &str) -> bool {
    let set = |s: &str| {
        list(&Some(s.to_string()))
            .into_iter()
            .map(|i| i.to_ascii_lowercase())
            .collect::<std::collections::BTreeSet<_>>()
    };
    set(orig) == set(trans)
}

/// Destination NAT on arrival. `Err` is a rule that may apply and cannot be
/// decided, for the hop's notes.
pub fn dnat(
    b: &Box_,
    zones_in: &[String],
    zones_out: Option<&[String]>,
    src: IpAddr,
    dst: IpAddr,
    proto: Option<u8>,
    port: Option<u16>,
) -> Result<Option<Rewrite>, String> {
    for r in &b.nat {
        // A static rule written the source way round (ASA `static (inside,outside) real mapped`)
        // is also the destination rule for traffic to the mapped address.
        let reverse_static =
            r.kind.contains("static") && r.orig_dst.is_none() && r.trans_dst.is_none();
        let twice = asa_twice_static(b, r);
        // From the far side: to the mapped source, from the real destination.
        if twice {
            let real_far = r.trans_dst.clone().or_else(|| r.orig_dst.clone());
            let back = addr_match(&list(&r.trans_src), dst, &[])
                .and(addr_match(&list(&real_far), src, &[]))
                .and(zone_ok(&r.out_zone_if, zones_in));
            if back != Tri::No {
                let real = r.orig_src.clone().unwrap_or_default();
                if unchanged(&real, r.trans_src.as_deref().unwrap_or(&real)) {
                    match back {
                        Tri::Yes => return Ok(None),
                        _ => continue,
                    }
                }
                return match (back, single(&real)) {
                    (Tri::Yes, Some(now)) => Ok(Some(Rewrite {
                        rule: rule_name(r),
                        kind: r.kind.clone(),
                        field: "destination".into(),
                        was: dst.to_string(),
                        now: now.to_string(),
                    })),
                    (Tri::Unknown(why), _) => Err(format!(
                        "NAT rule {} may translate the destination: {why}.",
                        rule_name(r)
                    )),
                    _ => Err(format!("NAT rule {} translates the destination to {real}, more than one address; which one this flow gets is the device's choice.", rule_name(r))),
                };
            }
        }
        let (orig, trans) = if reverse_static {
            (r.trans_src.clone(), r.orig_src.clone())
        } else if nat_kind_is_dst(r) {
            (r.orig_dst.clone(), r.trans_dst.clone())
        } else {
            continue;
        };
        let (Some(orig), Some(trans)) = (orig, trans) else {
            continue;
        };
        let mut m = addr_match(&list(&Some(orig.clone())), dst, &[]);
        if !reverse_static {
            m = m
                .and(zone_ok(&r.in_zone_if, zones_in))
                .and(addr_match(&list(&r.orig_src), src, &[]))
                .and(svc_match_on(
                    kind(b).unwrap_or(Kind::Other),
                    &list(&r.service),
                    proto,
                    port,
                ));
            if let Some(z) = zones_out {
                m = m.and(zone_ok(&r.out_zone_if, z));
            }
        }
        match m {
            Tri::No => continue,
            Tri::Unknown(why) => {
                return Err(format!(
                    "NAT rule {} may translate the destination: {why}.",
                    rule_name(r)
                ))
            }
            // It is this rule's, which leaves the destination as it is, and
            // no rule after it is asked.
            Tri::Yes if twice && unchanged(&orig, &trans) => return Ok(None),
            Tri::Yes => {
                let Some(now) = single(&trans) else {
                    return Err(format!("NAT rule {} translates the destination to {trans}, more than one address; which one this flow gets is the device's choice.", rule_name(r)));
                };
                return Ok(Some(Rewrite {
                    rule: rule_name(r),
                    kind: r.kind.clone(),
                    field: "destination".into(),
                    was: dst.to_string(),
                    now: now.to_string(),
                }));
            }
        }
    }
    Ok(None)
}

/// Source NAT on the way out. `egress_ip` is the address of the interface
/// it leaves by, which "interface" translation uses. A rule that keeps the
/// flow out of the ones after it is said in `notes`.
pub fn snat(
    b: &Box_,
    flow: &Flow,
    egress_ip: Option<IpAddr>,
    notes: &mut Vec<String>,
) -> Result<Option<Rewrite>, String> {
    let Flow {
        zones_in,
        zones_out,
        src,
        dst,
        proto,
        port,
        ..
    } = *flow;
    for r in &b.nat {
        let twice = asa_twice_static(b, r);
        if !twice && (!nat_kind_is_src(r) || (r.kind.contains("static") && r.orig_dst.is_some())) {
            continue;
        }
        let Some(orig) = r.orig_src.clone() else {
            continue;
        };
        // The destination here is the translated one, the rule's real one.
        let far = match (&r.trans_dst, twice) {
            (Some(real), true) => list(&Some(real.clone())),
            _ => list(&r.orig_dst),
        };
        let m = addr_match(&list(&Some(orig.clone())), src, &[])
            .and(zone_ok(&r.in_zone_if, zones_in))
            .and(zone_ok(&r.out_zone_if, zones_out))
            .and(addr_match(&far, dst, &[]))
            .and(svc_match_on(
                kind(b).unwrap_or(Kind::Other),
                &list(&r.service),
                proto,
                port,
            ));
        match m {
            Tri::No => continue,
            Tri::Unknown(why) => {
                return Err(format!(
                    "NAT rule {} may translate the source: {why}.",
                    rule_name(r)
                ))
            }
            Tri::Yes if twice && unchanged(&orig, r.trans_src.as_deref().unwrap_or(&orig)) => {
                notes.push(format!(
                    "NAT rule {} is for this flow and leaves its source as it is; no rule after it is asked.",
                    rule_name(r)
                ));
                return Ok(None);
            }
            Tri::Yes => {
                let t = r.trans_src.clone().unwrap_or_default();
                let tl = t.trim().to_ascii_lowercase();
                let now = if tl.is_empty()
                    || tl.contains("interface")
                    || tl == "masquerade"
                    || tl == "egress"
                {
                    match egress_ip {
                        Some(a) => a,
                        None => return Err(format!("NAT rule {} translates the source to the outgoing interface's address, which was not collected.", rule_name(r))),
                    }
                } else {
                    // A pool may be named by the interface whose address
                    // it is (PAN-OS `src: ethernet1/1 203.0.113.10`).
                    match single(&t).or(r.trans_src_ip).or_else(|| b.address_on(&t)) {
                        Some(a) => a,
                        None => return Err(format!("NAT rule {} translates the source to {t}, which the tables do not resolve to one address.", rule_name(r))),
                    }
                };
                return Ok(Some(Rewrite {
                    rule: rule_name(r),
                    kind: r.kind.clone(),
                    field: "source".into(),
                    was: src.to_string(),
                    now: now.to_string(),
                }));
            }
        }
    }
    Ok(None)
}

/// FortiOS translates the source per policy — `set nat enable` —
/// to the egress interface's address, or to the named IP pool's. `None`
/// when the policy does no NAT; `Err` when it does and the address cannot
/// be said.
pub fn policy_snat(
    b: &Box_,
    policy: Option<&str>,
    src: IpAddr,
    egress_ip: Option<IpAddr>,
) -> Option<Result<Rewrite, String>> {
    let p = b.fw.iter().find(|p| Some(p.label().as_str()) == policy)?;
    if !p.nat {
        return None;
    }
    let label = p.label();
    let now = match &p.pool {
        Some(pool) => {
            // The pool's rows arrive as NAT rules named after it (`show firewall ippool`), their first address in `trans_src`.
            match b.nat.iter().find(|r| r.seq.eq_ignore_ascii_case(pool)).and_then(|r| r.trans_src.as_deref()).and_then(single) {
                Some(a) => a,
                None => return Some(Err(format!("policy {label} translates the source to IP pool {pool}, whose range was not collected."))),
            }
        }
        None => match egress_ip {
            Some(a) => a,
            None => return Some(Err(format!("policy {label} translates the source to the outgoing interface's address, which was not collected."))),
        },
    };
    Some(Ok(Rewrite {
        rule: label,
        kind: if p.pool.is_some() {
            "policy nat (ip pool)".into()
        } else {
            "policy nat".into()
        },
        field: "source".into(),
        was: src.to_string(),
        now: now.to_string(),
    }))
}

fn rule_name(r: &NatRule) -> String {
    nat_label(&r.seq, r.section.as_deref())
}

/// A NAT rule's name in a rewrite: its number, and its section where the
/// device numbers each section from 1, so rule 1 of one section is not
/// taken for rule 1 of another.
pub fn nat_label(seq: &str, section: Option<&str>) -> String {
    let seq = seq.trim();
    match (
        seq.is_empty(),
        section.map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (true, _) => "(unnamed)".into(),
        (false, Some(s)) => format!("{seq} in section {s}"),
        (false, None) => seq.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn addresses_in_every_form_and_an_unknown_object_is_unknown() {
        assert_eq!(addr_match(&v(&["all"]), a("192.0.2.1"), &[]), Tri::Yes);
        assert_eq!(
            addr_match(&v(&["192.0.2.0/24"]), a("192.0.2.1"), &[]),
            Tri::Yes
        );
        assert_eq!(
            addr_match(&v(&["192.0.2.0 255.255.255.0"]), a("192.0.2.1"), &[]),
            Tri::Yes
        );
        assert_eq!(
            addr_match(&v(&["host 192.0.2.1"]), a("192.0.2.1"), &[]),
            Tri::Yes
        );
        assert_eq!(
            addr_match(&v(&["192.0.2.1-192.0.2.9"]), a("192.0.2.5"), &[]),
            Tri::Yes
        );
        assert_eq!(
            addr_match(&v(&["198.51.100.0/24"]), a("192.0.2.1"), &[]),
            Tri::No
        );
        assert!(matches!(
            addr_match(&v(&["WEB-SERVERS"]), a("192.0.2.1"), &[]),
            Tri::Unknown(_)
        ));
        assert_eq!(
            addr_match(&v(&["VIP-WEB"]), a("192.0.2.1"), &v(&["vip-web"])),
            Tri::Yes
        );
        // A definite match beats an unknown object in the same list.
        assert_eq!(
            addr_match(&v(&["WEB-SERVERS", "192.0.2.0/24"]), a("192.0.2.1"), &[]),
            Tri::Yes
        );
    }

    /// A service's name means what the vendor whose policy it is in made
    /// it mean. One table was read for every vendor, and in it `HTTP` was
    /// 80 and 8080, which is PAN-OS's `service-http`: a FortiGate's policy
    /// on HTTP was said to allow TCP 8080, which the FortiGate denies.
    #[test]
    fn a_predefined_service_is_its_own_vendors() {
        assert_eq!(svc_match(&v(&["HTTP"]), Some(6), Some(8080)), Tri::No);
        assert_eq!(svc_match(&v(&["HTTP"]), Some(6), Some(80)), Tri::Yes);
        assert_eq!(svc_match(&v(&["www"]), Some(6), Some(8080)), Tri::No);
        assert_eq!(
            svc_match(&v(&["service-http"]), Some(6), Some(8080)),
            Tri::Yes,
            "PAN-OS's own name keeps both ports"
        );
        // FortiOS's own definitions, for a FortiGate's policies.
        let forti = |name: &str, proto: u8, port: u16| {
            svc_match_on(Kind::Forti, &v(&[name]), Some(proto), Some(port))
        };
        assert_eq!(
            (forti("SMB", 6, 445), forti("SMB", 6, 139)),
            (Tri::Yes, Tri::No)
        );
        assert_eq!(
            (forti("SAMBA", 6, 139), forti("SAMBA", 6, 445)),
            (Tri::Yes, Tri::No)
        );
        assert_eq!(
            (forti("SNMP", 6, 161), forti("SNMP", 17, 162)),
            (Tri::Yes, Tri::Yes)
        );
        assert_eq!(
            (forti("KERBEROS", 6, 464), forti("HTTP", 6, 8080)),
            (Tri::Yes, Tri::No)
        );
        // Elsewhere the names keep what they meant.
        assert_eq!(svc_match(&v(&["snmp"]), Some(6), Some(161)), Tri::No);
        assert_eq!(svc_match(&v(&["smb"]), Some(6), Some(139)), Tri::Yes);
    }

    #[test]
    fn services_by_vendor_name_by_port_and_without_a_port() {
        assert_eq!(svc_match(&v(&["HTTPS"]), Some(6), Some(443)), Tri::Yes);
        assert_eq!(svc_match(&v(&["HTTPS"]), Some(6), Some(22)), Tri::No);
        assert_eq!(svc_match(&v(&["tcp/8443"]), Some(6), Some(8443)), Tri::Yes);
        assert_eq!(svc_match(&v(&["udp/53"]), Some(6), Some(53)), Tri::No);
        assert_eq!(svc_match(&v(&["ALL"]), None, None), Tri::Yes);
        assert_eq!(svc_match(&v(&["PING"]), Some(1), None), Tri::Yes);
        assert!(matches!(
            svc_match(&v(&["HTTPS"]), None, None),
            Tri::Unknown(_)
        ));
        assert!(matches!(
            svc_match(&v(&["APP-CUSTOM"]), Some(6), Some(443)),
            Tri::Unknown(_)
        ));
    }
}
