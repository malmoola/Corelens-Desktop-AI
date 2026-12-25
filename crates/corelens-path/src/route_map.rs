//! Policy routing as IOS and NX-OS do it: a route-map that an interface
//! applies (`ip policy route-map`), or that the device applies to its own
//! packets (`ip local policy route-map`).
//!
//! Three replies make it up: `show ip policy` says which route-map is
//! applied where, `show route-map` what each entry matches and sets, and
//! `show ip access-lists` what the lists an entry matches on hold. The rules
//! are Cisco's own (IOS IP Routing: Protocol-Independent Configuration
//! Guide, Policy-Based Routing; Nexus 9000 Unicast Routing Configuration
//! Guide, Configuring Policy-Based Routing): the entries are asked in the
//! order of their numbers; an entry matches when every one of its match
//! clauses does, a clause when any of the lists it names permits the packet,
//! and an entry with none matches everything; a matched `permit` entry
//! routes the packet by its set clauses, a matched `deny` entry and no
//! matched entry at all leave it to the routing table.
//!
//! What a clause depends on that no table holds (the packet's length, a
//! prefix list, a list that was not read) is said, never guessed.
//!
//! Built from that documentation; no device's own replies have been read
//! with it yet.

use std::net::IpAddr;

use corelens_topology::ifname::key;
use corelens_topology::{DeviceIn, Row};
use serde_json::Value;

use crate::firewall::{self, Tri};

/// What the collector's reading of `show ip policy` says, as `applied`, in
/// the one row a device that applies no route-map gives.
pub const APPLIED_NOWHERE: &str = "nowhere";

/// Where a route-map is applied.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub map: String,
    /// The interface whose arriving packets it is asked about; `None` for
    /// the device's own packets.
    pub on: Option<String>,
}

/// One entry of a route-map, its clauses as the device writes them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub map: String,
    pub seq: String,
    pub permit: bool,
    pub matches: Vec<String>,
    pub sets: Vec<String>,
    /// Whether both lists of clauses were in the reply as read.
    pub read: bool,
    pub command: String,
}

impl Entry {
    pub fn label(&self) -> String {
        format!("Route-map {} entry {}", self.map, self.seq)
    }
}

/// One line of an access list.
#[derive(Debug, Clone, Default)]
pub struct AclLine {
    pub list: String,
    pub seq: String,
    pub permit: bool,
    pub proto: Option<String>,
    pub src: Option<String>,
    pub dst: Option<String>,
    pub src_port: Option<String>,
    pub dst_port: Option<String>,
    /// What else the line asks for that no flow states (`established`, an
    /// ICMP type).
    pub also: Option<String>,
}

/// What a device's replies say of policy routing by route-map.
#[derive(Debug, Clone, Default)]
pub struct RouteMaps {
    /// Where each is applied, none where the device said nowhere; `None`
    /// where it was not asked or did not say.
    pub applied: Option<Vec<Applied>>,
    pub entries: Vec<Entry>,
    pub lists: Vec<AclLine>,
}

/// The flow a route-map is asked about.
pub struct Flow {
    pub src: IpAddr,
    pub dst: IpAddr,
    pub proto: Option<u8>,
    pub port: Option<u16>,
    pub src_port: Option<u16>,
}

/// What an entry that applies does with the packet.
#[derive(Debug, Clone, PartialEq)]
pub enum Set {
    /// To the first of these next hops that is on an attached subnet;
    /// `recursive`, to the one they are routed to.
    NextHops {
        hops: Vec<IpAddr>,
        recursive: bool,
    },
    /// Out of the first of these interfaces.
    Interfaces(Vec<String>),
    /// These, only where the table has no route but the default.
    DefaultNextHops(Vec<IpAddr>),
    DefaultInterfaces(Vec<String>),
    /// Looked up in this VRF's table.
    Vrf(String),
}

/// What an applied route-map comes to for a flow.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome<'a> {
    /// The entry decides, by these, asked in this order.
    Set(&'a Entry, Vec<Set>),
    /// The entry decides that the routing table does.
    Table(&'a Entry),
    /// No entry matches.
    NoMatch,
    /// Whether the entry applies, or what it does, is not known.
    Unknown(&'a Entry, String),
    /// The route-map's entries were not read.
    Unread,
}

fn said(r: &Row, k: &str) -> Option<String> {
    r.get(k)
        .map(str::to_string)
        .or_else(|| match r.extra.get(k)? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// A clause list as the template gives it: a list, or one line; absent,
/// it was not read.
fn clauses(r: &Row, k: &str) -> Option<Vec<String>> {
    let tidy = |s: &str| {
        let s = s.trim();
        (!s.is_empty()).then(|| s.to_string())
    };
    match r.extra.get(k)? {
        Value::Array(a) => Some(
            a.iter()
                .filter_map(Value::as_str)
                .filter_map(tidy)
                .collect(),
        ),
        Value::String(s) => Some(s.lines().filter_map(tidy).collect()),
        _ => None,
    }
}

impl RouteMaps {
    pub fn read(d: &DeviceIn) -> RouteMaps {
        let mut out = RouteMaps::default();
        for r in d.rows("policy_route") {
            if said(r, "applied").is_some_and(|a| a == APPLIED_NOWHERE) {
                out.applied.get_or_insert_with(Vec::new);
                continue;
            }
            if let Some(map) = said(r, "applies") {
                let on = said(r, "in_if").filter(|i| !i.eq_ignore_ascii_case("local"));
                out.applied
                    .get_or_insert_with(Vec::new)
                    .push(Applied { map, on });
                continue;
            }
            if !r.command.contains("route_map") || said(r, "in_if").is_some() {
                continue;
            }
            let (Some(map), Some(seq)) = (said(r, "name"), said(r, "seq")) else {
                continue;
            };
            let (matches, sets) = (clauses(r, "match_clauses"), clauses(r, "set_clauses"));
            out.entries.push(Entry {
                map,
                seq,
                permit: said(r, "action").is_some_and(|a| a.eq_ignore_ascii_case("permit")),
                read: matches.is_some() && sets.is_some() && said(r, "action").is_some(),
                matches: matches.unwrap_or_default(),
                sets: sets.unwrap_or_default(),
                command: r.command.clone(),
            });
        }
        out.entries
            .sort_by_key(|e| e.seq.parse::<u32>().unwrap_or(u32::MAX));
        if out.applied.is_none() {
            return out;
        }
        for r in d.rows("acl") {
            let (Some(list), Some(action)) = (said(r, "name"), said(r, "action")) else {
                continue;
            };
            // A line whose time range is not in force matches nothing.
            if said(r, "state").is_some_and(|s| s.eq_ignore_ascii_case("inactive")) {
                continue;
            }
            let also: Vec<String> = [
                "tcp_flag",
                "icmp_type",
                "modifiers",
                "service_object_group_name",
            ]
            .iter()
            .filter_map(|k| said(r, k))
            .filter(|v| !matches!(v.as_str(), "log" | "log-input"))
            .collect();
            out.lists.push(AclLine {
                list,
                seq: said(r, "seq").unwrap_or_default(),
                permit: action.eq_ignore_ascii_case("permit"),
                proto: said(r, "proto"),
                src: said(r, "src"),
                dst: said(r, "dst"),
                src_port: said(r, "src_port"),
                dst_port: said(r, "dst_port"),
                also: (!also.is_empty()).then(|| also.join(" ")),
            });
        }
        out
    }

    /// The route-map asked about a packet arriving on `in_if`, or, with
    /// `own`, about the device's own.
    pub fn applied_to(&self, in_if: Option<&str>, own: bool) -> Option<&Applied> {
        self.applied.as_ref()?.iter().find(|a| match (&a.on, own) {
            (None, own) => own,
            (Some(_), true) => false,
            (Some(on), false) => in_if.is_some_and(|i| key(i) == key(on)),
        })
    }

    pub fn decide(&self, map: &str, f: &Flow) -> Outcome<'_> {
        let mut entries = self.entries.iter().filter(|e| e.map == map).peekable();
        if entries.peek().is_none() {
            return Outcome::Unread;
        }
        for e in entries {
            if !e.read {
                return Outcome::Unknown(e, "its match and set clauses were not read".into());
            }
            let m = e
                .matches
                .iter()
                .fold(Tri::Yes, |m, clause| m.and(self.clause(clause, f)));
            match m {
                Tri::No => continue,
                Tri::Unknown(why) => return Outcome::Unknown(e, why),
                Tri::Yes if !e.permit => return Outcome::Table(e),
                Tri::Yes => {}
            }
            return match sets(&e.sets) {
                Err(clause) => Outcome::Unknown(
                    e,
                    format!("it matches, and what `set {clause}` does with the packet is not worked out here"),
                ),
                Ok(s) if s.is_empty() => Outcome::Table(e),
                Ok(s) => Outcome::Set(e, s),
            };
        }
        Outcome::NoMatch
    }

    /// Whether one match clause holds: `ip address (access-lists): A B`,
    /// `length 150 200`.
    fn clause(&self, clause: &str, f: &Flow) -> Tri {
        let t = clause.trim();
        let low = t.to_ascii_lowercase();
        if low.starts_with("ip address") && !low.contains("prefix-list") {
            let names = t.split_once(':').map(|(_, n)| n).unwrap_or(&t[10..]);
            let mut unknown = None;
            for name in names.split_whitespace() {
                match self.permits(name, f) {
                    Tri::Yes => return Tri::Yes,
                    Tri::No => {}
                    Tri::Unknown(why) => {
                        unknown.get_or_insert(why);
                    }
                }
            }
            return unknown.map_or(Tri::No, Tri::Unknown);
        }
        if low.starts_with("ipv6 address") {
            return Tri::No;
        }
        if low.starts_with("length") {
            return Tri::Unknown(format!(
                "it matches on the packet's {t}, which a trace does not know"
            ));
        }
        Tri::Unknown(format!("whether its `match {t}` holds is not known"))
    }

    /// Whether an access list permits the flow: by its first line that
    /// matches, and not at all where none does.
    fn permits(&self, list: &str, f: &Flow) -> Tri {
        let mut lines = self.lists.iter().filter(|l| l.list == list).peekable();
        if lines.peek().is_none() {
            return Tri::Unknown(format!(
                "the access list {list} it matches on is not in the collected tables"
            ));
        }
        for l in lines {
            match line(l, f) {
                Tri::No => continue,
                Tri::Yes if l.permit => return Tri::Yes,
                Tri::Yes => return Tri::No,
                Tri::Unknown(why) => {
                    return Tri::Unknown(format!(
                        "it matches on the access list {list}, and of its line {} {why}",
                        l.seq
                    ))
                }
            }
        }
        Tri::No
    }
}

fn line(l: &AclLine, f: &Flow) -> Tri {
    let of = |v: &Option<String>, ip: IpAddr| match v {
        None => Tri::Yes,
        Some(v) => address(v, ip),
    };
    let proto = match (&l.proto, f.proto) {
        (None, _) => Tri::Yes,
        (Some(p), _) if matches!(p.to_ascii_lowercase().as_str(), "ip" | "ipv4" | "any") => {
            Tri::Yes
        }
        (Some(p), Some(have)) => match number(p) {
            Some(n) if n == have => Tri::Yes,
            Some(_) => Tri::No,
            None => Tri::Unknown(format!("the protocol {p} is not known here")),
        },
        (Some(p), None) => Tri::Unknown(format!(
            "it is for {p}, and the flow's protocol was not given"
        )),
    };
    of(&l.src, f.src)
        .and(of(&l.dst, f.dst))
        .and(proto)
        .and(port(&l.src_port, f.src_port, "source port"))
        .and(port(&l.dst_port, f.port, "port"))
        .and(match &l.also {
            None => Tri::Yes,
            Some(also) => Tri::Unknown(format!("it asks for `{also}`, which a flow does not say")),
        })
}

/// A protocol as IOS and NX-OS write it in an access list.
fn number(p: &str) -> Option<u8> {
    firewall::proto_number(p).or_else(|| {
        Some(match p.trim().to_ascii_lowercase().as_str() {
            "igmp" => 2,
            "ipinip" | "ipip" => 4,
            "gre" => 47,
            "esp" => 50,
            "ahp" => 51,
            "eigrp" => 88,
            "ospf" => 89,
            "nos" => 94,
            "pim" => 103,
            "pcp" => 108,
            "sctp" => 132,
            _ => return None,
        })
    })
}

/// `any`, a prefix, or a network with a wildcard that has no prefix length
/// (`10.0.0.0 0.255.0.255`); an object group is not in these tables.
fn address(want: &str, ip: IpAddr) -> Tri {
    if let (Some((net, wild)), IpAddr::V4(ip)) = (want.trim().split_once(' '), ip) {
        if let (Ok(net), Ok(wild)) = (
            net.parse::<std::net::Ipv4Addr>(),
            wild.trim().parse::<std::net::Ipv4Addr>(),
        ) {
            let care = !u32::from(wild);
            return match u32::from(net) & care == u32::from(ip) & care {
                true => Tri::Yes,
                false => Tri::No,
            };
        }
    }
    match firewall::addr_match(&[want.trim().to_string()], ip, &[]) {
        Tri::Unknown(_) => Tri::Unknown(format!("what {want} holds was not collected")),
        known => known,
    }
}

/// A port test as an access list writes it: `eq 443`, `eq www 8080`, `neq
/// 22`, `gt 1023`, `lt 1024`, `range 5000 6000`.
fn port(want: &Option<String>, have: Option<u16>, which: &str) -> Tri {
    let Some(want) = want else {
        return Tri::Yes;
    };
    let mut words = want.split_whitespace();
    let op = words.next().unwrap_or_default().to_ascii_lowercase();
    let ports: Option<Vec<u16>> = words
        .map(|w| firewall::port_number(&w.to_ascii_lowercase()))
        .collect();
    let (Some(ports), Some(have)) = (ports.filter(|p| !p.is_empty()), have) else {
        return Tri::Unknown(match have {
            None => format!("it is for {which} {want}, and the flow's {which} was not given"),
            Some(_) => format!("the {which} {want} is not known here"),
        });
    };
    let holds = match (op.as_str(), ports.as_slice()) {
        ("eq", any) => any.contains(&have),
        ("neq", none) => !none.contains(&have),
        ("gt", [p]) => have > *p,
        ("lt", [p]) => have < *p,
        ("range", [a, z]) => (*a..=*z).contains(&have),
        _ => return Tri::Unknown(format!("the {which} {want} is not known here")),
    };
    if holds {
        Tri::Yes
    } else {
        Tri::No
    }
}

/// An entry's set clauses in the order IOS asks them (next hop, interface,
/// default next hop, default interface), with those that steer nothing (a
/// precedence, a DSCP, a tag) left out. An error is a clause that steers and
/// cannot be read.
fn sets(clauses: &[String]) -> Result<Vec<Set>, String> {
    let (mut hops, mut ifs, mut d_hops, mut d_ifs, mut vrf) =
        (vec![], vec![], vec![], vec![], vec![]);
    for clause in clauses {
        let c = clause.trim();
        let low = c.to_ascii_lowercase();
        // The words after `head`: every address among them, a tracked one
        // the device says is down left out.
        let addresses = |head: &str| -> Result<Vec<IpAddr>, String> {
            let found: Vec<IpAddr> = c[head.len()..]
                .split_whitespace()
                .filter_map(|w| w.trim_matches(',').parse().ok())
                .collect();
            if found.is_empty() {
                return Err(c.to_string());
            }
            Ok(found)
        };
        let names = |head: &str| -> Vec<String> {
            c[head.len()..]
                .split_whitespace()
                .map(|w| w.trim_matches(',').to_string())
                .collect()
        };
        if low.starts_with("ip default next-hop") {
            d_hops.extend(addresses("ip default next-hop")?);
        } else if low.starts_with("ip next-hop peer-address")
            || low.starts_with("ip next-hop unchanged")
        {
            return Err(c.to_string());
        } else if low.starts_with("ip next-hop") {
            if low.contains("[down]") {
                continue;
            }
            let recursive = low.contains("recursive");
            hops.push(Set::NextHops {
                hops: addresses("ip next-hop")?,
                recursive,
            });
        } else if low.starts_with("default interface") {
            d_ifs.extend(names("default interface"));
        } else if low.starts_with("interface") {
            ifs.extend(names("interface"));
        } else if low.starts_with("vrf") {
            vrf.push(Set::Vrf(names("vrf").join(" ")));
        } else if low.starts_with("global") || low.starts_with("ip global") {
            if low.contains("next-hop") {
                return Err(c.to_string());
            }
            vrf.push(Set::Vrf("default".into()));
        } else if low.contains("next-hop") && !low.starts_with("ipv6") {
            // `ip vrf X next-hop …`, and forms of other releases.
            return Err(c.to_string());
        }
    }
    let list = |v: Vec<String>| (!v.is_empty()).then_some(v);
    Ok(vrf
        .into_iter()
        .chain(hops)
        .chain(list(ifs).map(Set::Interfaces))
        .chain((!d_hops.is_empty()).then_some(Set::DefaultNextHops(d_hops)))
        .chain(list(d_ifs).map(Set::DefaultInterfaces))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flow(dst: &str, proto: Option<u8>, port: Option<u16>) -> Flow {
        Flow {
            src: "10.40.10.21".parse().unwrap(),
            dst: dst.parse().unwrap(),
            proto,
            port,
            src_port: None,
        }
    }

    fn acl(seq: &str, permit: bool, proto: &str, dst: &str, dst_port: Option<&str>) -> AclLine {
        AclLine {
            list: "WEB".into(),
            seq: seq.into(),
            permit,
            proto: Some(proto.into()),
            src: Some("10.40.10.0/24".into()),
            dst: Some(dst.into()),
            dst_port: dst_port.map(str::to_string),
            ..Default::default()
        }
    }

    fn maps(entries: &[(&str, bool, &[&str], &[&str])]) -> RouteMaps {
        RouteMaps {
            applied: Some(vec![Applied {
                map: "PBR".into(),
                on: Some("Gi0/1".into()),
            }]),
            entries: entries
                .iter()
                .map(|(seq, permit, m, s)| Entry {
                    map: "PBR".into(),
                    seq: seq.to_string(),
                    permit: *permit,
                    matches: m.iter().map(|c| c.to_string()).collect(),
                    sets: s.iter().map(|c| c.to_string()).collect(),
                    read: true,
                    command: "show_route_map".into(),
                })
                .collect(),
            lists: vec![
                acl("10", false, "ip", "10.0.0.0 0.255.255.255", None),
                acl("20", true, "tcp", "any", Some("eq www 443")),
            ],
        }
    }

    const TO_WEB: &[&str] = &["ip address (access-lists): WEB"];
    const HOP: &[&str] = &["ip precedence 5", "ip next-hop 192.0.2.1 192.0.2.5"];

    #[test]
    fn an_entry_is_asked_by_its_access_list_and_the_next_where_it_does_not_match() {
        let m = maps(&[("10", true, TO_WEB, HOP), ("20", false, &[], &[])]);
        let of = |f: &Flow| match m.decide("PBR", f) {
            Outcome::Set(e, s) => format!("{} {s:?}", e.seq),
            Outcome::Table(e) => format!("{} table", e.seq),
            Outcome::Unknown(e, why) => format!("{} ? {why}", e.seq),
            other => format!("{other:?}"),
        };
        assert_eq!(
            of(&flow("198.51.100.7", Some(6), Some(443))),
            "10 NextHops { hops: [192.0.2.1, 192.0.2.5], recursive: false }"
                .replace("10 NextHops", "10 [NextHops")
                + "]"
        );
        // The list's own deny, a port it does not name and a protocol it
        // does not: the next entry, which leaves it to the table.
        for f in [
            flow("10.1.1.1", Some(6), Some(443)),
            flow("198.51.100.7", Some(6), Some(25)),
            flow("198.51.100.7", Some(17), Some(443)),
        ] {
            assert_eq!(of(&f), "20 table");
        }
        // A flow that does not say is not decided.
        let vague = of(&flow("198.51.100.7", None, None));
        assert!(
            vague.starts_with("10 ? ") && vague.contains("protocol"),
            "{vague}"
        );
        let f = flow("198.51.100.7", Some(6), Some(443));
        let deny = maps(&[("10", false, TO_WEB, HOP)]);
        assert!(matches!(deny.decide("PBR", &f), Outcome::Table(_)));
        let miss = maps(&[("10", true, TO_WEB, HOP)]);
        assert_eq!(
            miss.decide("PBR", &flow("10.1.1.1", None, None)),
            Outcome::NoMatch
        );
        assert_eq!(miss.decide("OTHER", &f), Outcome::Unread);
    }

    #[test]
    fn what_no_table_holds_is_said_and_not_guessed() {
        let f = flow("198.51.100.7", Some(6), Some(443));
        for (clause, says) in [
            ("length 150 200", "packet's length 150 200"),
            ("ip address (access-lists): GONE", "access list GONE"),
            ("ip address prefix-lists: PFX", "prefix-lists: PFX"),
        ] {
            let m = maps(&[("10", true, &[clause], HOP)]);
            match m.decide("PBR", &f) {
                Outcome::Unknown(_, why) => assert!(why.contains(says), "{why}"),
                other => panic!("{clause}: {other:?}"),
            }
        }
        let odd = maps(&[("10", true, &[], &["ip vrf BLUE next-hop 192.0.2.1"])]);
        assert!(matches!(odd.decide("PBR", &f), Outcome::Unknown(..)));
    }

    #[test]
    fn set_clauses_are_asked_in_the_order_the_device_asks_them() {
        let s = sets(
            &[
                "default interface Null0",
                "ip default next-hop 192.0.2.9",
                "interface Serial0/0",
                "ip next-hop verify-availability 192.0.2.1 10 track 1  [down]",
                "ip next-hop verify-availability 192.0.2.5 20 track 2  [up]",
                "ip dscp af21",
            ]
            .map(str::to_string),
        )
        .unwrap();
        assert_eq!(
            s,
            [
                Set::NextHops {
                    hops: vec!["192.0.2.5".parse().unwrap()],
                    recursive: false
                },
                Set::Interfaces(vec!["Serial0/0".into()]),
                Set::DefaultNextHops(vec!["192.0.2.9".parse().unwrap()]),
                Set::DefaultInterfaces(vec!["Null0".into()]),
            ]
        );
    }
}
