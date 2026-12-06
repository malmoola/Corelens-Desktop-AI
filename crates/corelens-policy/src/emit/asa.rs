//! A policy set as Cisco ASA configuration: network and service objects
//! and groups, one access list bound inbound on each mapped interface, and
//! NAT where the source's NAT has an ASA form.

use std::collections::BTreeMap;

use super::{gaps, header, map_side, renamed, Assumption, Book, Def, Map, Member, Report};
use crate::model::{Action, Addr, AddrRef, PolicySet, RuleNat, Svc, SvcRef, Vendor};
use crate::report::{nat_form, not_mapped, NatForm, NotMapped, Target};

/// A host published under another address: an ASA object static NAT.
struct Publish {
    object: String,
    real: String,
    mapped: String,
    mapped_if: String,
}

pub fn emit(set: &PolicySet, map: &Map) -> Report {
    let target = Target::Asa;
    let mut not = not_mapped(set, target);
    let mut assumptions: Vec<Assumption> = Vec::new();
    let mut book = Book::new(target);
    for builtin in ["any", "any4", "any6", "interface"] {
        book.taken.insert(builtin.into());
    }
    let interfaces = map.targets();
    if interfaces.is_empty() && !set.rules.is_empty() {
        not.push(NotMapped::new(format!("{}'s rules", set.name), "zone", "Not translated: the map names no ASA interface, and an ASA list applies on an interface.".into(), set.rules.iter().map(|r| r.cite.clone()).collect()));
    }

    let mut publishes: Vec<Publish> = Vec::new();
    let mut any_real = Vec::new();
    for n in &set.nat {
        let Ok(NatForm::Publish {
            name,
            real,
            mapped,
            mapped_if,
            ..
        }) = nat_form(set, n, target)
        else {
            continue;
        };
        let mapped_if = match &mapped_if {
            Some(z) => match map.get(z) {
                Some(t) => t.clone(),
                None => {
                    not.push(NotMapped::new(
                        n.label(),
                        "zone",
                        format!("Not translated: the map gives no ASA interface for {z}."),
                        n.cites.clone(),
                    ));
                    continue;
                }
            },
            None => "any".into(),
        };
        let object = book.fresh(&format!("{name}-real"));
        any_real.extend(n.cites.clone());
        publishes.push(Publish {
            object,
            real,
            mapped,
            mapped_if,
        });
    }

    let mut lists: BTreeMap<String, Vec<String>> =
        interfaces.iter().map(|i| (i.clone(), Vec::new())).collect();
    let mut nat_lines: Vec<String> = Vec::new();
    let mut egress = Vec::new();
    let mut every_if = Vec::new();
    let mut quiet_logs = Vec::new();
    for rule in &set.rules {
        if interfaces.is_empty() {
            break;
        }
        let g = gaps(set, rule, target, map);
        if !g.is_empty() {
            for x in g {
                if !not.contains(&x) {
                    not.push(x);
                }
            }
            continue;
        }
        let label = rule.label();
        let from = map_side(&rule.from, map).unwrap_or_default();
        let to = map_side(&rule.to, map).unwrap_or_default();
        let on = if from.is_empty() {
            every_if.push(rule.cite.clone());
            interfaces.clone()
        } else {
            from.clone()
        };
        if !to.is_empty() {
            egress.push((rule.cite.clone(), label.clone(), to.clone()));
        }
        let src = addr_spec(&mut book, set, &rule.src, &format!("{label}-src"));
        let dst = addr_spec(&mut book, set, &rule.dst, &format!("{label}-dst"));
        let (proto, port) = svc_spec(&mut book, set, &rule.services, &format!("{label}-svc"));
        let action = if rule.action == Action::Allow {
            "permit"
        } else {
            "deny"
        };
        let log = match (set.vendor, rule.log.as_deref()) {
            (Vendor::Fortios, Some("all")) => " log",
            (Vendor::Asa, Some("log")) => " log",
            (Vendor::Fortios, Some("disable")) | (_, None) | (Vendor::Asa, _) => "",
            (_, Some(_)) => {
                quiet_logs.push(rule.cite.clone());
                ""
            }
        };
        let inactive = if rule.enabled { "" } else { " inactive" };
        for i in &on {
            let list = list_name(i);
            lists.entry(i.clone()).or_default().push(format!(
                "access-list {list} extended {action} {proto} {src} {dst}{port}{log}{inactive}"
            ));
        }
        if rule.nat == RuleNat::Interface {
            for r in &rule.src {
                let name = if r.resolved.contains(&Addr::Any) {
                    "any".to_string()
                } else {
                    book.addresses(set, std::slice::from_ref(r), &format!("{label}-nat"))
                        .unwrap_or_else(|| "any".into())
                };
                for s in &on {
                    for d in &to {
                        nat_lines.push(format!(
                            "nat ({s},{d}) after-auto source dynamic {name} interface{inactive}"
                        ));
                    }
                }
            }
        }
    }

    // Literal members a network group cannot hold in place become objects.
    let order = book.order.clone();
    for name in &order {
        if let Some(Def::AddrGroup(ms)) = book.defs.get(name).cloned() {
            let named = ms
                .iter()
                .map(|m| match m {
                    Member::Lit(a @ (Addr::Range { .. } | Addr::Fqdn { .. })) => {
                        Member::Name(book.lit_addr(a))
                    }
                    other => other.clone(),
                })
                .collect();
            book.defs.insert(name.clone(), Def::AddrGroup(named));
        }
    }

    let mut text = header(set, target, "!", &not);
    // Objects first, then groups, each after what it holds.
    let leaves = book.order.iter().filter(|n| !book.defs[*n].is_group());
    let groups = book.order.iter().filter(|n| book.defs[*n].is_group());
    for n in leaves.chain(groups) {
        text.push_str(&definition(&book, n));
    }
    for p in &publishes {
        text.push_str(&format!(
            "object network {}\n host {}\n nat (any,{}) static {}\n",
            p.object, p.real, p.mapped_if, p.mapped
        ));
    }
    for i in &interfaces {
        let list = list_name(i);
        for line in &lists[i] {
            text.push_str(line);
            text.push('\n');
        }
        let closing = format!("access-list {list} extended deny ip any any");
        if lists[i].last() != Some(&closing) {
            text.push_str(&closing);
            text.push('\n');
        }
        text.push_str(&format!("access-group {list} in interface {i}\n"));
    }
    for l in &nat_lines {
        text.push_str(l);
        text.push('\n');
    }

    if !interfaces.is_empty() {
        let cites = set.implicit.iter().flat_map(|i| i.cites.clone()).collect();
        assumptions.push(Assumption {
            text: format!(
                "Every mapped interface ({}) gets an inbound list ending in `deny ip any any`, so its security level decides nothing and what no rule allows is denied, as {} denies it. The interfaces are taken to exist with these names.",
                interfaces.join(", "),
                set.vendor.label()
            ),
            cites,
        });
    }
    if !every_if.is_empty() {
        assumptions.push(Assumption {
            text: "A rule from any zone is written into every mapped interface's list.".into(),
            cites: every_if,
        });
    }
    for (cite, label, to) in egress {
        assumptions.push(Assumption {
            text: format!("{label} lets traffic leave only by {}; an ASA list bound inbound cannot say that, so its line matches whatever interface the destination routes to. It is the same only where the destination routes out of {}.", to.join(", "), to.join(", ")),
            cites: vec![cite],
        });
    }
    if !quiet_logs.is_empty() {
        assumptions.push(Assumption { text: "These policies log only security events on FortiOS; the ASA line has no `log` keyword, and the ASA logs denied connections to syslog by default.".into(), cites: quiet_logs });
    }
    if !nat_lines.is_empty() {
        assumptions.push(Assumption {
            text: "A FortiOS policy's NAT becomes a manual NAT rule after the object rules (`after-auto`), translating the policy's sources to the leaving interface's address; it applies to that traffic whichever rule allowed it. A disabled policy's NAT rule is written `inactive`.".into(),
            cites: set.rules.iter().filter(|r| r.nat == RuleNat::Interface).map(|r| r.cite.clone()).collect(),
        });
    }
    if !publishes.is_empty() {
        assumptions.push(Assumption {
            text: "Each virtual IP becomes an object static NAT from any interface; the list lines that allowed its traffic name the server's real address, as the ASA's lists see real addresses.".into(),
            cites: any_real,
        });
    }
    assumptions.extend(renamed(&book));
    Report {
        text,
        not_mapped: not,
        assumptions,
    }
}

fn list_name(interface: &str) -> String {
    super::clean(Target::Asa, &format!("{interface}_access_in"))
}

/// One side of a line: `any`, `host a`, `a m`, or an object or group.
fn addr_spec(book: &mut Book, set: &PolicySet, refs: &[AddrRef], group: &str) -> String {
    if let [r] = refs {
        let literal = !r.named || set.vip(&r.written).is_some();
        if literal {
            if let [Addr::Net { net }] = r.resolved.as_slice() {
                let (a, m) = crate::model::dotted(net).unwrap_or_default();
                return if crate::model::is_host(net) {
                    format!("host {a}")
                } else {
                    format!("{a} {m}")
                };
            }
        }
    }
    match book.addresses(set, refs, group) {
        None => "any".into(),
        Some(n) if book.defs.get(&n).map(Def::is_group).unwrap_or(false) => {
            format!("object-group {n}")
        }
        Some(n) => format!("object {n}"),
    }
}

/// A line's protocol, and the port after its destination.
fn svc_spec(book: &mut Book, set: &PolicySet, refs: &[SvcRef], group: &str) -> (String, String) {
    if let [r] = refs {
        if !r.named {
            if let [Svc::Proto { proto, ports }] = r.resolved.as_slice() {
                return (
                    proto_word(*proto),
                    port_words(*ports)
                        .map(|p| format!(" {p}"))
                        .unwrap_or_default(),
                );
            }
        }
    }
    match book.services(set, refs, group) {
        None => ("ip".into(), String::new()),
        Some(n) if book.defs.get(&n).map(Def::is_group).unwrap_or(false) => {
            (format!("object-group {n}"), String::new())
        }
        Some(n) => (format!("object {n}"), String::new()),
    }
}

fn proto_word(p: u8) -> String {
    match p {
        6 => "tcp".into(),
        17 => "udp".into(),
        1 => "icmp".into(),
        n => n.to_string(),
    }
}

fn port_words(ports: Option<(u16, u16)>) -> Option<String> {
    match ports? {
        (a, z) if a == z => Some(format!("eq {a}")),
        (a, z) => Some(format!("range {a} {z}")),
    }
}

fn svc_line(s: &Svc) -> String {
    match s {
        Svc::Proto { proto, ports } if *proto == 6 || *proto == 17 => match port_words(*ports) {
            Some(p) => format!("{} destination {p}", proto_word(*proto)),
            None => proto_word(*proto),
        },
        Svc::Proto { proto, .. } => proto_word(*proto),
        _ => "ip".into(),
    }
}

fn definition(book: &Book, name: &str) -> String {
    let group_or_object = |n: &str, object: &str| {
        if book.defs.get(n).map(Def::is_group).unwrap_or(false) {
            format!(" group-object {n}\n")
        } else {
            format!(" {object} object {n}\n")
        }
    };
    match &book.defs[name] {
        Def::Addr(a) => format!("object network {name}\n {}\n", addr_line(a)),
        Def::AddrGroup(ms) => {
            let mut s = format!("object-group network {name}\n");
            for m in ms {
                match m {
                    Member::Name(n) => s.push_str(&group_or_object(n, "network-object")),
                    Member::Lit(a) => s.push_str(&format!(
                        " network-object {}\n",
                        addr_line(a).trim_start_matches("subnet ")
                    )),
                }
            }
            s
        }
        Def::Svc(v) => format!("object service {name}\n service {}\n", svc_line(v)),
        Def::SvcGroup(ms) => {
            let mut s = format!("object-group service {name}\n");
            for m in ms {
                match m {
                    Member::Name(n) => s.push_str(&group_or_object(n, "service-object")),
                    Member::Lit(v) => s.push_str(&format!(" service-object {}\n", svc_line(v))),
                }
            }
            s
        }
    }
}

fn addr_line(a: &Addr) -> String {
    match a {
        Addr::Net { net } => {
            let (ip, m) = crate::model::dotted(net).unwrap_or_default();
            if crate::model::is_host(net) {
                format!("host {ip}")
            } else {
                format!("subnet {ip} {m}")
            }
        }
        Addr::Range { from, to } => format!("range {from} {to}"),
        Addr::Fqdn { name } => format!("fqdn {name}"),
        _ => String::new(),
    }
}
